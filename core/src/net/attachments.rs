//! File data travels on its own authenticated protocol so old clients can
//! continue syncing metadata and large transfers do not delay note edits.
use super::{LIMIT, Result, Shared, read, send};
use crate::storage::AttachmentMode;
use iroh::{
    Endpoint, EndpointAddr,
    endpoint::{Connection, RecvStream, SendStream},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::Notify,
    task::JoinSet,
    time::{sleep, timeout},
};

pub(super) const ALPN: &[u8] = b"commonplace/blob-sync/1";
pub(super) const FETCH_TIMEOUT: Duration = Duration::from_secs(120);
const IDLE: Duration = Duration::from_secs(22);
const CONNECTION_IDLE: Duration = Duration::from_secs(8);
const CHUNK: usize = 128 * 1024;

#[derive(Serialize, Deserialize)]
struct Request {
    space: String,
    // No hash means an inventory exchange.
    hash: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Inventory {
    mode: AttachmentMode,
    hashes: BTreeSet<String>,
}

#[derive(Serialize, Deserialize)]
struct FileHeader {
    size: u64,
}

// A device that cannot dial its peer (e.g. an inbound firewall) can request
// the file when that peer next opens an authenticated inventory connection.
#[derive(Default)]
pub(super) struct Requests(Mutex<BTreeMap<String, BTreeMap<String, usize>>>);

impl Requests {
    fn register(&self, space: &str, hash: &str) -> Registration<'_> {
        *self
            .0
            .lock()
            .unwrap()
            .entry(space.into())
            .or_default()
            .entry(hash.into())
            .or_default() += 1;
        Registration {
            requests: self,
            space: space.into(),
            hash: hash.into(),
        }
    }

    fn contains(&self, space: &str, hash: &str) -> bool {
        self.0
            .lock()
            .unwrap()
            .get(space)
            .is_some_and(|hashes| hashes.contains_key(hash))
    }
}

struct Registration<'a> {
    requests: &'a Requests,
    space: String,
    hash: String,
}

impl Drop for Registration<'_> {
    fn drop(&mut self) {
        let mut spaces = self.requests.0.lock().unwrap();
        if let Some(hashes) = spaces.get_mut(&self.space) {
            if let Some(count) = hashes.get_mut(&self.hash) {
                *count -= 1;
                if *count == 0 {
                    hashes.remove(&self.hash);
                }
            }
            if hashes.is_empty() {
                spaces.remove(&self.space);
            }
        }
    }
}

// Cancellation or an interrupted transfer must never leave a partially
// downloaded file visible as a completed attachment.
struct Download(PathBuf);
impl Drop for Download {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

async fn dial(ep: &Endpoint, db: &Shared, space: &str, peer: &str) -> Result<Connection> {
    let addresses = {
        let store = db.lock().unwrap();
        store.check(space, peer)?;
        store.config.spaces[space].peers[peer].addresses.clone()
    };
    let mut addr = EndpointAddr::new(peer.parse()?);
    for ip in addresses {
        addr = addr.with_ip_addr(ip);
    }
    Ok(timeout(IDLE, ep.connect(addr, ALPN)).await??)
}

fn inventory(db: &Shared, space: &str, peer: &str) -> Result<Inventory> {
    let store = db.lock().unwrap();
    store.check(space, peer)?;
    Ok(Inventory {
        mode: store.attachment_mode(space)?,
        hashes: store.attachment_inventory(space)?,
    })
}

fn record(db: &Shared, space: &str, peer: &str, remote: &Inventory) -> Result<()> {
    let mut store = db.lock().unwrap();
    store.check(space, peer)?;
    let references = store.attachment_refs(space)?;
    let hashes = remote
        .hashes
        .iter()
        .filter(|hash| references.contains_key(*hash))
        .cloned()
        .collect();
    store.record_attachments(space, peer, remote.mode, hashes)
}

async fn send_json<T: Serialize>(tx: &mut SendStream, message: &T) -> Result<()> {
    let bytes = serde_json::to_vec(message)?;
    timeout(IDLE, send(tx, &bytes)).await??;
    Ok(())
}

async fn read_json<T: for<'de> Deserialize<'de>>(rx: &mut RecvStream, limit: usize) -> Result<T> {
    Ok(serde_json::from_slice(
        &timeout(IDLE, read(rx, limit)).await??,
    )?)
}

async fn begin(
    conn: &Connection,
    space: &str,
    hash: Option<String>,
) -> Result<(SendStream, RecvStream)> {
    let (mut tx, rx) = timeout(IDLE, conn.open_bi()).await??;
    send_json(
        &mut tx,
        &Request {
            space: space.into(),
            hash,
        },
    )
    .await?;
    Ok((tx, rx))
}

async fn end(rx: &mut RecvStream) -> Result<()> {
    if !timeout(IDLE, rx.read_to_end(0)).await??.is_empty() {
        return Err("Unexpected attachment stream data".into());
    }
    Ok(())
}

async fn exchange_inventory(
    conn: &Connection,
    db: &Shared,
    space: &str,
    peer: &str,
) -> Result<(Inventory, Inventory)> {
    let local = inventory(db, space, peer)?;
    let (mut tx, mut rx) = begin(conn, space, None).await?;
    send_json(&mut tx, &local).await?;
    tx.finish()?;
    let remote = read_json(&mut rx, LIMIT).await?;
    end(&mut rx).await?;
    record(db, space, peer, &remote)?;
    Ok((local, remote))
}

pub(super) async fn respond(
    conn: &Connection,
    db: &Shared,
    wake: &Arc<Notify>,
    requests: &Arc<Requests>,
) -> Result<()> {
    let peer = conn.remote_id().to_string();
    // Each stream is independently authorized. An inventory can be followed
    // by any number of file requests on the same connection.
    loop {
        let Ok(Ok((mut tx, mut rx))) = timeout(CONNECTION_IDLE, conn.accept_bi()).await else {
            return Ok(());
        };
        let request: Request = read_json(&mut rx, 4096).await?;
        db.lock().unwrap().check(&request.space, &peer)?;
        let reverse = if let Some(hash) = request.hash {
            end(&mut rx).await?;
            if serve_file(db, &request.space, &peer, &hash, &mut tx)
                .await
                .is_err()
            {
                let _ = tx.reset(0u32.into());
                continue;
            }
            Vec::new()
        } else {
            let remote = read_json(&mut rx, LIMIT).await?;
            end(&mut rx).await?;
            record(db, &request.space, &peer, &remote)?;
            let local = inventory(db, &request.space, &peer)?;
            send_json(&mut tx, &local).await?;
            missing(db, requests, &request.space, &local, &remote)?
        };
        tx.finish()?;
        timeout(IDLE, tx.stopped()).await??;
        if !reverse.is_empty() {
            // QUIC streams work in both directions. Reuse an inbound connection
            // to pull files even if the initiator cannot accept incoming dials.
            // Keep serving other requests on this connection during the pull.
            let (conn, db, wake, requests, space, peer) = (
                conn.clone(),
                db.clone(),
                wake.clone(),
                requests.clone(),
                request.space,
                peer.clone(),
            );
            tokio::spawn(async move {
                let _ =
                    download_missing(&conn, &db, &wake, &requests, &space, &peer, reverse).await;
            });
        }
    }
}

async fn serve_file(
    db: &Shared,
    space: &str,
    peer: &str,
    hash: &str,
    tx: &mut SendStream,
) -> Result<()> {
    let (path, size) = {
        let store = db.lock().unwrap();
        store.check(space, peer)?;
        let size = *store
            .attachment_refs(space)?
            .get(hash)
            .ok_or("Unreferenced attachment")?;
        (store.attachment_path(space, hash)?, size)
    };
    if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() == size) {
        return Err("Attachment size changed".into());
    }
    let mut file = File::open(path)?;
    send_json(tx, &FileHeader { size }).await?;
    let mut buffer = vec![0; CHUNK];
    let mut remaining = size;
    while remaining > 0 {
        let length = remaining.min(CHUNK as u64) as usize;
        file.read_exact(&mut buffer[..length])?;
        timeout(IDLE, tx.write_all(&buffer[..length])).await??;
        remaining -= length as u64;
    }
    Ok(())
}

async fn get_file(
    conn: &Connection,
    db: &Shared,
    space: &str,
    peer: &str,
    hash: &str,
    requests: Option<&Requests>,
) -> Result<bool> {
    let (path, size) = {
        let store = db.lock().unwrap();
        store.check(space, peer)?;
        let refs = store.attachment_refs(space)?;
        let size = *refs.get(hash).ok_or("Unreferenced attachment")?;
        let path = store.attachment_path(space, hash)?;
        if fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() == size) {
            return Ok(false);
        }
        (path, size)
    };
    let (mut tx, mut rx) = begin(conn, space, Some(hash.into())).await?;
    tx.finish()?;
    let header: FileHeader = read_json(&mut rx, 256).await?;
    if header.size != size {
        return Err("Attachment size does not match the note".into());
    }
    let temp_path = path.with_file_name(format!(".download-{}.tmp", uuid::Uuid::now_v7()));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&temp_path)?;
    let download = Download(temp_path);
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0; CHUNK];
    let mut remaining = size;
    while remaining > 0 {
        if let Some(requests) = requests
            && !wanted(db, requests, space, hash)?
        {
            return Err("Attachment request cancelled".into());
        }
        let length = remaining.min(CHUNK as u64) as usize;
        timeout(IDLE, rx.read_exact(&mut buffer[..length])).await??;
        file.write_all(&buffer[..length])?;
        hasher.update(&buffer[..length]);
        remaining -= length as u64;
    }
    end(&mut rx).await?;
    if hasher.finalize().to_hex().as_str() != hash {
        return Err("Attachment checksum failed".into());
    }
    if let Some(requests) = requests
        && !wanted(db, requests, space, hash)?
    {
        return Err("Attachment request cancelled".into());
    }
    file.sync_all()?;
    drop(file);
    let mut store = db.lock().unwrap();
    // Revoking a peer or moving/deleting the note during transfer must not
    // commit its data into the old space.
    store.check(space, peer)?;
    store.commit_attachment(space, hash, size, &download.0)?;
    Ok(true)
}

fn wanted(db: &Shared, requests: &Requests, space: &str, hash: &str) -> Result<bool> {
    Ok(
        db.lock().unwrap().attachment_mode(space)? == AttachmentMode::Full
            || requests.contains(space, hash),
    )
}

fn missing(
    db: &Shared,
    requests: &Requests,
    space: &str,
    local: &Inventory,
    remote: &Inventory,
) -> Result<Vec<String>> {
    let store = db.lock().unwrap();
    let full = store.attachment_mode(space)? == AttachmentMode::Full;
    Ok(store
        .attachment_refs(space)?
        .keys()
        .filter(|hash| {
            remote.hashes.contains(*hash)
                && !local.hashes.contains(*hash)
                && (full || requests.contains(space, hash))
        })
        .cloned()
        .collect())
}

async fn download_missing(
    conn: &Connection,
    db: &Shared,
    wake: &Notify,
    requests: &Requests,
    space: &str,
    peer: &str,
    missing: Vec<String>,
) -> Result<()> {
    let mut downloaded = false;
    for hash in missing {
        if wanted(db, requests, space, &hash)?
            && let Ok(changed) = get_file(conn, db, space, peer, &hash, Some(requests)).await
        {
            downloaded |= changed;
        }
    }
    if downloaded {
        wake.notify_one();
        // The other side can record the complete replica immediately.
        exchange_inventory(conn, db, space, peer).await?;
    }
    Ok(())
}

pub(super) async fn sync(
    ep: &Endpoint,
    db: &Shared,
    wake: &Arc<Notify>,
    requests: &Arc<Requests>,
    space: &str,
    peer: &str,
) -> Result<()> {
    let conn = dial(ep, db, space, peer).await?;
    let (server, db_clone, wake_clone, requests_clone) =
        (conn.clone(), db.clone(), wake.clone(), requests.clone());
    // The remote device may need files from us over this outbound connection.
    // The idle timeout also bounds its lifetime after our own transfer ends.
    tokio::spawn(async move {
        let _ = respond(&server, &db_clone, &wake_clone, &requests_clone).await;
    });
    let (local, remote) = exchange_inventory(&conn, db, space, peer).await?;
    let missing = missing(db, requests, space, &local, &remote)?;
    download_missing(&conn, db, wake, requests, space, peer, missing).await
}

pub(super) async fn fetch(
    ep: &Endpoint,
    db: &Shared,
    wake: &Notify,
    requests: &Requests,
    space: &str,
    hash: &str,
) -> Result<()> {
    let (peers, path, size) = {
        let store = db.lock().unwrap();
        let size = *store
            .attachment_refs(space)?
            .get(hash)
            .ok_or("Unreferenced attachment")?;
        if store.attachment_inventory(space)?.contains(hash) {
            return Ok(());
        }
        (
            store.config.spaces[space]
                .peers
                .keys()
                .cloned()
                .collect::<Vec<_>>(),
            store.attachment_path(space, hash)?,
            size,
        )
    };
    let unavailable =
        "Attachment is unavailable. Connect to a paired device that has a copy and try again.";
    if peers.is_empty() {
        return Err(unavailable.into());
    }
    let _registration = requests.register(space, hash);
    wake.notify_one();
    let mut attempts = JoinSet::new();
    for peer in peers {
        let (ep, db, space, hash) = (ep.clone(), db.clone(), space.to_owned(), hash.to_owned());
        attempts.spawn(async move {
            let conn = dial(&ep, &db, &space, &peer).await?;
            get_file(&conn, &db, &space, &peer, &hash, None).await
        });
    }
    let found = timeout(FETCH_TIMEOUT, async {
        loop {
            if fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() == size) {
                return true;
            }
            tokio::select! {
                Some(result)=attempts.join_next(),if !attempts.is_empty()=>{
                    if let Ok(Ok(_)) = result { return true; }
                },
                _=sleep(Duration::from_millis(200))=>{},
            }
        }
    })
    .await
    .unwrap_or(false);
    if found
        || db
            .lock()
            .unwrap()
            .attachment_inventory(space)?
            .contains(hash)
    {
        wake.notify_one();
        Ok(())
    } else {
        Err(unavailable.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Core,
        storage::{Peer, Store},
    };
    use iroh::endpoint::presets;
    use serde_json::{Value, json};
    use std::time::Instant;

    fn call(core: &Core, command: Value) -> Result<Value> {
        let result = core.call(command);
        match result["error"].as_str() {
            Some(error) => Err(error.to_owned().into()),
            None => Ok(result),
        }
    }

    fn wait_for(mut ready: impl FnMut() -> bool) {
        let start = Instant::now();
        while !ready() {
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "Attachment sync did not finish"
            );
            std::thread::sleep(Duration::from_millis(80));
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires local UDP networking"]
    async fn attachment_requests_work_when_source_cannot_accept_dials() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let input = tmp.path().join("input.txt");
        let bytes = vec![42; CHUNK * 2 + 3];
        fs::write(&input, &bytes)?;
        let mut source = Store::open(&tmp.path().join("source"))?;
        let mut receiver = Store::open(&tmp.path().join("receiver"))?;
        let plan = source.plan_import(&json!({"path":input}))?;
        let note = source.import_file(plan.transfer()?)?;
        let space = note["space"].as_str().unwrap().to_owned();
        let hash = note["blob"].as_str().unwrap().to_owned();
        let source_ep = Endpoint::builder(presets::Minimal)
            .secret_key(source.key.clone())
            .alpns(vec![ALPN.to_vec()])
            .bind()
            .await?;
        let receiver_ep = Endpoint::builder(presets::Minimal)
            .secret_key(receiver.key.clone())
            .alpns(vec![ALPN.to_vec()])
            .bind()
            .await?;
        let receiver_id = receiver_ep.id().to_string();
        let source_id = source_ep.id().to_string();
        source.add_space(
            &space,
            "Personal",
            Some((
                receiver_id.clone(),
                Peer {
                    addresses: super::super::addresses(&receiver_ep),
                    ..Peer::default()
                },
            )),
        )?;
        receiver.add_space(
            &space,
            "Personal",
            Some((
                source_id,
                Peer {
                    addresses: super::super::addresses(&source_ep),
                    ..Peer::default()
                },
            )),
        )?;
        receiver.set_attachment_mode(&space, "on-demand")?;
        let changes = source.spaces[&space].delta(&receiver.spaces[&space].version())?;
        receiver.spaces.get_mut(&space).unwrap().merge(&changes)?;
        let (source, receiver) = (Arc::new(Mutex::new(source)), Arc::new(Mutex::new(receiver)));
        let requests = Arc::new(Requests::default());
        let source_requests = Arc::new(Requests::default());
        let wake = Arc::new(Notify::new());
        let blocked_ep = source_ep.clone();
        let blocked = tokio::spawn(async move {
            while let Some(incoming) = blocked_ep.accept().await {
                incoming.ignore();
            }
        });
        let serving = {
            let (ep, db, wake, requests) = (
                receiver_ep.clone(),
                receiver.clone(),
                wake.clone(),
                requests.clone(),
            );
            tokio::spawn(async move {
                while let Some(incoming) = ep.accept().await {
                    if let Ok(connection) = incoming.await {
                        let (db, wake, requests) = (db.clone(), wake.clone(), requests.clone());
                        tokio::spawn(async move {
                            let _ = respond(&connection, &db, &wake, &requests).await;
                        });
                    }
                }
            })
        };
        // The on-demand device cannot dial the source. Its pending request
        // must be picked up when the source opens an outbound sync connection.
        let fetching = {
            let (ep, db, wake, requests, space, hash) = (
                receiver_ep.clone(),
                receiver.clone(),
                wake.clone(),
                requests.clone(),
                space.clone(),
                hash.clone(),
            );
            tokio::spawn(async move { fetch(&ep, &db, &wake, &requests, &space, &hash).await })
        };
        timeout(Duration::from_secs(5), async {
            while !requests.contains(&space, &hash) {
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await?;
        sync(
            &source_ep,
            &source,
            &wake,
            &source_requests,
            &space,
            &receiver_id,
        )
        .await?;
        timeout(Duration::from_secs(10), fetching).await???;
        let opened = receiver
            .lock()
            .unwrap()
            .plan_open_file(note["id"].as_str().unwrap())?
            .materialize()?;
        assert_eq!(fs::read(opened["path"].as_str().unwrap())?, bytes);
        blocked.abort();
        serving.abort();
        Ok(())
    }

    #[test]
    #[ignore = "requires local UDP networking"]
    fn on_demand_then_full_attachment_replication() -> Result<()> {
        let source_root = tempfile::tempdir()?;
        let receiver_root = tempfile::tempdir()?;
        let input = tempfile::tempdir()?;
        // Larger than the streaming buffer, with a partial final chunk.
        let first = vec![7; CHUNK * 3 + 5];
        let second = vec![13; CHUNK * 2 + 11];
        let first_path = input.path().join("first.bin");
        let second_path = input.path().join("second.bin");
        fs::write(&first_path, &first)?;
        fs::write(&second_path, &second)?;
        let source = Core::open(source_root.path())?;
        let receiver = Core::open(receiver_root.path())?;
        wait_for(|| {
            source.call(json!({"op":"status"}))["network"] == "ready"
                && receiver.call(json!({"op":"status"}))["network"] == "ready"
        });
        let space = call(&source, json!({"op":"status"}))?["default"].clone();
        call(
            &source,
            json!({"op":"attachment_mode","space":space,"mode":"full"}),
        )?;
        let invite = call(&source, json!({"op":"invite","space":space}))?;
        call(&receiver, json!({"op":"join","ticket":invite["ticket"]}))?;
        call(
            &receiver,
            json!({"op":"attachment_mode","space":space,"mode":"on-demand"}),
        )?;

        let one = call(&source, json!({"op":"import_file","path":first_path}))?;
        let first_id = &one["id"];
        wait_for(|| receiver.call(json!({"op":"get","id":first_id}))["id"] == *first_id);
        assert_eq!(
            call(&receiver, json!({"op":"get","id":first_id}))?["file-available"],
            false
        );
        let opened = call(&receiver, json!({"op":"open_file","id":first_id}))?;
        assert_eq!(fs::read(opened["path"].as_str().unwrap())?, first);
        assert_eq!(
            call(&receiver, json!({"op":"get","id":first_id}))?["file-available"],
            true
        );

        call(
            &receiver,
            json!({"op":"attachment_mode","space":space,"mode":"full"}),
        )?;
        let two = call(&source, json!({"op":"import_file","path":second_path}))?;
        let second_id = &two["id"];
        wait_for(|| receiver.call(json!({"op":"get","id":second_id}))["file-available"] == true);
        let opened = call(&receiver, json!({"op":"open_file","id":second_id}))?;
        assert_eq!(fs::read(opened["path"].as_str().unwrap())?, second);
        wait_for(|| {
            source.call(json!({"op":"status"}))["spaces"]
                .as_array()
                .is_some_and(|spaces| {
                    spaces.iter().any(|item| {
                        item["id"] == space
                            && item["peers"].as_array().is_some_and(|peers| {
                                peers
                                    .iter()
                                    .any(|peer| peer["attachments-complete"] == true)
                            })
                    })
                })
        });
        Ok(())
    }
}
