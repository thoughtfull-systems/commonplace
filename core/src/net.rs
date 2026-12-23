//! Direct LAN sync. iroh authenticates both ends, an invitation grants one
//! public key access to one space. Never hold a store lock across network I/O.
mod attachments;
mod callback;
use super::{Result, Shared, now};
use crate::storage::{Peer, Store, valid_id};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as BASE64};
use iroh::{
    Endpoint, EndpointAddr,
    endpoint::{Connection, RecvStream, SendStream, presets},
};
use iroh_mdns_address_lookup::MdnsAddressLookup;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    net::SocketAddr,
    sync::{Arc, mpsc},
    time::Duration,
};
use tokio::{
    sync::{Notify, broadcast, mpsc as channel},
    time::{sleep, timeout},
};

const PROTOCOL: &[u8] = b"commonplace/memo-sync/1";
const PREFIX: &str = "commonplace:join/";
const LIMIT: usize = 128 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Ticket {
    space: String,
    device: String,
    addresses: Vec<SocketAddr>,
    secret: String,
}
#[derive(Serialize, Deserialize)]
struct Hello {
    space: String,
    secret: Option<String>,
    addresses: Vec<SocketAddr>,
    version: Vec<u8>,
}
#[derive(Serialize, Deserialize)]
struct Reply {
    name: String,
    version: Vec<u8>,
    addresses: Vec<SocketAddr>,
}

impl Store {
    pub fn invite(&mut self, space: &str) -> Result<Value> {
        if !self.config.spaces.contains_key(space) {
            return Err("Unknown space".into());
        }
        if self.network != "ready" {
            return Err(format!("Network: {}", self.network).into());
        }
        let mut secret = [0; 24];
        getrandom::fill(&mut secret).map_err(|e| e.to_string())?;
        let ticket = Ticket {
            space: space.into(),
            device: self.key.public().to_string(),
            addresses: self.addresses.clone(),
            secret: BASE64.encode(secret),
        };
        self.invites.retain(|_, (_, until)| *until > now());
        self.invites
            .insert(ticket.secret.clone(), (space.into(), now() + 600_000));
        Ok(json!({"ticket":format!("{PREFIX}{}",BASE64.encode(serde_json::to_vec(&ticket)?))}))
    }
    fn check(&self, space: &str, peer: &str) -> Result<()> {
        if self
            .config
            .spaces
            .get(space)
            .is_some_and(|s| s.peers.contains_key(peer))
        {
            Ok(())
        } else {
            Err("Space not paired".into())
        }
    }
    fn authorize(&mut self, hello: &Hello, peer: &str) -> Result<()> {
        if let Some(secret) = &hello.secret {
            let (space, expires) = self.invites.remove(secret).ok_or("Invalid invitation")?;
            if space != hello.space || expires < now() {
                return Err("Expired invitation".into());
            }
            let mut config = self.config.clone();
            config
                .spaces
                .get_mut(&space)
                .ok_or("No such space")?
                .peers
                .insert(
                    peer.into(),
                    Peer {
                        addresses: hello.addresses.clone(),
                        ..Peer::default()
                    },
                );
            self.configure(config)?;
        }
        self.check(&hello.space, peer)
    }
    fn merged(&mut self, space: &str, peer: &str, bytes: &[u8], wake: &Notify) -> Result<()> {
        self.check(space, peer)?;
        if self
            .spaces
            .get_mut(space)
            .ok_or("Unknown space")?
            .merge(bytes)?
        {
            self.generation += 1;
            wake.notify_one();
            self.catch_up(&Value::Null)?;
        }
        Ok(())
    }
    fn record(&mut self, space: &str, peer: &str, addresses: &[SocketAddr]) -> Result<()> {
        let mut config = self.config.clone();
        let p = config
            .spaces
            .get_mut(space)
            .and_then(|s| s.peers.get_mut(peer))
            .ok_or("No longer paired")?;
        let save = addresses != p.addresses || p.synced == 0 || now() / 60_000 != p.synced / 60_000;
        p.synced = now();
        p.error.clear();
        p.addresses = addresses.to_vec();
        if save {
            self.configure(config)?;
        } else {
            self.config = config;
        }
        Ok(())
    }
}

type Join = (Ticket, mpsc::SyncSender<Result<Value>>);
type Fetch = (String, String, mpsc::SyncSender<Result<()>>);
pub struct Network {
    wake: Arc<Notify>,
    join: channel::UnboundedSender<Join>,
    fetch: channel::UnboundedSender<Fetch>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Network {
    pub fn start(db: Shared) -> Result<Self> {
        let wake = Arc::new(Notify::new());
        let notify = wake.clone();
        let (join, rx) = channel::unbounded_channel();
        let (fetch, fetches) = channel::unbounded_channel();
        let worker = std::thread::Builder::new()
            .name("commonplace-sync".into())
            .spawn(move || {
                let result = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
                    .map_err(Into::into)
                    .and_then(|rt| rt.block_on(run(db.clone(), notify, rx, fetches)));
                if let Err(e) = result {
                    db.lock().unwrap().network = e.to_string();
                }
            })?;
        Ok(Self {
            wake,
            join,
            fetch,
            worker: Some(worker),
        })
    }
    pub fn wake(&self) {
        self.wake.notify_one();
    }
    pub fn fetch(&self, space: &str, hash: &str) -> Result<()> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.fetch
            .send((space.into(), hash.into(), tx))
            .map_err(|_| "Networking unavailable")?;
        rx.recv_timeout(attachments::FETCH_TIMEOUT + Duration::from_secs(2))?
    }
    pub fn join(&self, text: &str) -> Result<Value> {
        let text = text
            .trim()
            .strip_prefix(PREFIX)
            .ok_or("Expected a Commonplace invitation")?;
        if text.len() > 8192 {
            return Err("Invalid invitation".into());
        }
        let ticket: Ticket = serde_json::from_slice(&BASE64.decode(text)?)?;
        if ticket.secret.is_empty() || !valid_id(&ticket.space) {
            return Err("Invalid space identifier".into());
        }
        let (tx, rx) = mpsc::sync_channel(1);
        self.join
            .send((ticket, tx))
            .map_err(|_| "Networking unavailable")?;
        rx.recv_timeout(Duration::from_secs(22))?
    }
}
impl Drop for Network {
    fn drop(&mut self) {
        // Last sender closes the command channel and stops the runtime.
        self.join = channel::unbounded_channel().0;
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn addresses(endpoint: &Endpoint) -> Vec<SocketAddr> {
    let mut addrs: Vec<_> = endpoint.addr().ip_addrs().copied().collect();
    if addrs.is_empty() {
        // An isolated host can still run two instances for offline testing.
        for addr in endpoint
            .bound_sockets()
            .into_iter()
            .filter(SocketAddr::is_ipv4)
        {
            addrs.push(SocketAddr::from(([127, 0, 0, 1], addr.port())));
        }
    }
    addrs
}

async fn run(
    db: Shared,
    wake: Arc<Notify>,
    mut rx: channel::UnboundedReceiver<Join>,
    mut fetches: channel::UnboundedReceiver<Fetch>,
) -> Result<()> {
    let key = db.lock().unwrap().key.clone();
    let mut builder = Endpoint::builder(presets::Minimal)
        .secret_key(key)
        .alpns(vec![
            PROTOCOL.to_vec(),
            callback::ALPN.to_vec(),
            attachments::ALPN.to_vec(),
        ]);
    if let Ok(port) = std::env::var("COMMONPLACE_PORT") {
        let port: u16 = port.parse()?;
        builder = builder
            .clear_ip_transports()
            .bind_addr(SocketAddr::from(([0, 0, 0, 0], port)))?;
    }
    let endpoint = builder.bind().await?;
    // Direct addresses in the invitation work even on networks without multicast.
    if let Ok(lookup) = MdnsAddressLookup::builder().build(endpoint.id()) {
        callback::listen(endpoint.clone(), db.clone(), wake.clone(), &lookup).await;
        endpoint.address_lookup()?.add(lookup);
    }
    {
        let mut store = db.lock().unwrap();
        store.addresses = addresses(&endpoint);
        store.network = "ready".into();
    }
    let callbacks = broadcast::Sender::new(8);
    let permits = Arc::new(tokio::sync::Semaphore::new(16));
    let attachment_permits = Arc::new(tokio::sync::Semaphore::new(8));
    let attachment_requests = Arc::new(attachments::Requests::default());
    let mut syncs = tokio::task::JoinSet::new();
    let mut attachment_syncs = tokio::task::JoinSet::new();
    let mut attachment_active = HashSet::new();
    // Drive each (space, peer) independently. One unreachable device must
    // never postpone a second edit to an online device until its timeout.
    let mut active: HashSet<(String, String)> = HashSet::new();
    let mut pending = HashSet::new();
    let mut tick = tokio::time::interval(Duration::from_secs(15));
    loop {
        for pair in pending.difference(&active).cloned().collect::<Vec<_>>() {
            pending.remove(&pair);
            let (space, device) = &pair;
            let peer = db
                .lock()
                .unwrap()
                .config
                .spaces
                .get(space)
                .and_then(|s| s.peers.get(device))
                .cloned();
            let Some(peer) = peer else { continue };
            active.insert(pair.clone());
            let (ep, db, wake) = (endpoint.clone(), db.clone(), wake.clone());
            syncs.spawn(async move {
                let (space, device) = &pair;
                let target = Ticket {
                    space: space.clone(),
                    device: device.clone(),
                    addresses: peer.addresses,
                    secret: String::new(),
                };
                let started = now();
                let metadata = connect(&ep, &db, &wake, target, None).await;
                let success = metadata.is_ok();
                if let Err(e) = metadata {
                    let mut store = db.lock().unwrap();
                    if let Some(p) = store
                        .config
                        .spaces
                        .get_mut(space)
                        .and_then(|s| s.peers.get_mut(device))
                        && p.synced < started
                    {
                        p.error = e.to_string();
                    }
                }
                (pair, success)
            });
        }
        tokio::select! {
            req=rx.recv()=> {
                let Some((target,tx))=req else {break;};
                let (ep,db,wake)=(endpoint.clone(),db.clone(),wake.clone());
                // Only one pairing request can advertise on this endpoint at a time.
                if callbacks.receiver_count() != 0 {
                    let _ = tx.send(Err("Already joining a space".into()));
                    continue;
                }
                let incoming = callbacks.subscribe();
                tokio::spawn(async move {let _=tx.send(connect(&ep,&db,&wake,target,Some(incoming)).await);});
                continue;
            },
            req=fetches.recv()=> {
                let Some((space,hash,tx))=req else {break;};
                let (ep,db,wake)=(endpoint.clone(),db.clone(),wake.clone());
                let requests=attachment_requests.clone();
                tokio::spawn(async move {
                    let result=attachments::fetch(&ep,&db,&wake,&requests,&space,&hash).await;
                    let _=tx.send(result);
                });
                continue;
            },
            incoming=endpoint.accept()=>{
                let Some(incoming)=incoming else {break;};
                let Ok(permit)=permits.clone().try_acquire_owned() else {continue;};
                let callbacks = callbacks.clone();
                let attachment_permits = attachment_permits.clone();
                let requests = attachment_requests.clone();
                let (ep,db,wake)=(endpoint.clone(),db.clone(),wake.clone());
                tokio::spawn(async move {
                    let Ok(Ok(connection))=timeout(Duration::from_secs(22),async {incoming.await}).await else {return;};
                    if connection.alpn() == callback::ALPN {
                        let _ = callbacks.send(connection);
                        return;
                    }
                    if connection.alpn() == attachments::ALPN {
                        let Ok(_attachment_guard)=attachment_permits.try_acquire_owned() else {return;};
                        drop(permit);
                        let _=attachments::respond(&connection,&db,&wake,&requests).await;
                        return;
                    }
                    let _guard=permit;
                    let _=timeout(Duration::from_secs(22),respond(&ep,&connection,&db,&wake)).await;
                });
                continue;
            }
            _=wake.notified()=>{ sleep(Duration::from_millis(150)).await; }
            _=tick.tick()=>{ let mut store = db.lock().unwrap();
                store.addresses=addresses(&endpoint);
                if let Err(error)=store.catch_up(&Value::Null){
                    eprintln!("Series catch-up failed: {error}");
                } }
            Some(done)=syncs.join_next(),if !syncs.is_empty()=>{
                let (pair,success)=done?;
                active.remove(&pair);
                if success && attachment_active.insert(pair.clone()) {
                    let (ep,db,wake)=(endpoint.clone(),db.clone(),wake.clone());
                    let requests=attachment_requests.clone();
                    attachment_syncs.spawn(async move {
                        let (space,device)=&pair;
                        // Attachment support is negotiated independently, so older peers
                        // still exchange all metadata successfully.
                        let _=attachments::sync(&ep,&db,&wake,&requests,space,device).await;
                        pair
                    });
                }
                continue;
            }
            Some(done)=attachment_syncs.join_next(),if !attachment_syncs.is_empty()=>{
                attachment_active.remove(&done?);
                continue;
            }
        }
        let store = db.lock().unwrap();
        for (space, entry) in &store.config.spaces {
            for device in entry.peers.keys() {
                pending.insert((space.clone(), device.clone()));
            }
        }
    }
    let _ = timeout(Duration::from_millis(700), endpoint.close()).await;
    Ok(())
}

async fn send(stream: &mut SendStream, data: &[u8]) -> Result<()> {
    if data.len() > LIMIT {
        return Err("Update exceeds sync limit".into());
    }
    stream.write_all(&(data.len() as u32).to_be_bytes()).await?;
    stream.write_all(data).await?;
    Ok(())
}
async fn read(stream: &mut RecvStream, limit: usize) -> Result<Vec<u8>> {
    let mut header = [0; 4];
    stream.read_exact(&mut header).await?;
    let size = u32::from_be_bytes(header) as usize;
    if size > limit {
        return Err("Oversized sync message".into());
    }
    let mut data = vec![0; size];
    stream.read_exact(&mut data).await?;
    Ok(data)
}
async fn respond(ep: &Endpoint, conn: &Connection, db: &Shared, wake: &Notify) -> Result<()> {
    let device = conn.remote_id().to_string();
    let (mut tx, mut rx) = conn.accept_bi().await?;
    let hello: Hello = serde_json::from_slice(&read(&mut rx, 65536).await?)?;
    let space = &hello.space;
    let (reply, delta) = {
        let mut store = db.lock().unwrap();
        store.authorize(&hello, &device)?;
        let s = &store.spaces[space];
        (
            Reply {
                name: store.space_name(space).ok_or("Unknown space")?,
                version: s.version(),
                addresses: addresses(ep),
            },
            s.delta(&hello.version)?,
        )
    };
    send(&mut tx, &serde_json::to_vec(&reply)?).await?;
    send(&mut tx, &delta).await?;
    let updates = read(&mut rx, LIMIT).await?;
    {
        let mut store = db.lock().unwrap();
        store.merged(space, &device, &updates, wake)?;
        store.record(space, &device, &hello.addresses)?;
    }
    send(&mut tx, b"ok").await?;
    tx.finish()?;
    let _ = tx.stopped().await;
    Ok(())
}
async fn connect(
    ep: &Endpoint,
    db: &Shared,
    wake: &Notify,
    target: Ticket,
    incoming: Option<broadcast::Receiver<Connection>>,
) -> Result<Value> {
    let message = if incoming.is_some() {
        "Pairing timed out. Keep both apps open on the same Wi-Fi. Check that the network allows local discovery and UDP between devices, or try inviting from the other device."
    } else {
        "Peer did not respond. Check that both devices are online on the same network."
    };
    timeout(
        Duration::from_secs(20),
        exchange(ep, db, wake, target, incoming),
    )
    .await
    .map_err(|_| message)?
}
async fn exchange(
    ep: &Endpoint,
    db: &Shared,
    wake: &Notify,
    target: Ticket,
    incoming: Option<broadcast::Receiver<Connection>>,
) -> Result<Value> {
    let Ticket {
        space,
        device,
        secret,
        addresses: direct,
    } = target;
    let joining = !secret.is_empty();
    let mut addr = EndpointAddr::new(device.parse()?);
    if addr.id == ep.id() {
        return Err("This invitation is from this device".into());
    }
    for ip in direct {
        addr = addr.with_ip_addr(ip);
    }
    let conn = match incoming {
        Some(rx) => callback::dial(ep, addr, &secret, rx).await?,
        None => ep.connect(addr, PROTOCOL).await?,
    };
    let (mut tx, mut rx) = conn.open_bi().await?;
    let version = {
        let store = db.lock().unwrap();
        if !joining {
            store.check(&space, &device)?;
        }
        store
            .spaces
            .get(&space)
            .map(|s| s.version())
            .unwrap_or_else(|| loro::VersionVector::default().encode())
    };
    let hello = Hello {
        space: space.clone(),
        version,
        secret: joining.then_some(secret),
        addresses: addresses(ep),
    };
    send(&mut tx, &serde_json::to_vec(&hello)?).await?;
    let reply: Reply = serde_json::from_slice(&read(&mut rx, 65536).await?)?;
    let updates = read(&mut rx, LIMIT).await?;
    let delta = {
        let mut store = db.lock().unwrap();
        if joining {
            let peer = Peer {
                addresses: reply.addresses.clone(),
                ..Peer::default()
            };
            store.add_space(&space, &reply.name, Some((device.clone(), peer)))?;
        }
        store.merged(&space, &device, &updates, wake)?;
        store.spaces[&space].delta(&reply.version)?
    };
    send(&mut tx, &delta).await?;
    tx.finish()?;
    if read(&mut rx, 32).await? != b"ok" {
        return Err("Peer did not confirm sync".into());
    }
    let mut store = db.lock().unwrap();
    store.record(&space, &device, &reply.addresses)?;
    Ok(json!({"id":space,"name":store.space_name(&space).ok_or("Unknown space")?}))
}
