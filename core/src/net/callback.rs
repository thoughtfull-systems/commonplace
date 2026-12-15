//! An inviter behind an inbound firewall can initiate the QUIC connection.
//! Only the direction of the connection changes. The joining device still
//! opens the stream and presents its ticket over the authenticated connection.
use super::{PROTOCOL, Result, Shared, addresses, now, respond};
use iroh::{Endpoint, EndpointAddr, EndpointId, endpoint::Connection};
use iroh_mdns_address_lookup::{DiscoveryEvent, MdnsAddressLookup};
use n0_future::StreamExt;
use std::{net::SocketAddr, sync::Arc, time::Duration};
use tokio::{
    sync::{Notify, broadcast},
    time::{sleep, timeout},
};

pub(super) const ALPN: &[u8] = b"commonplace/pair-back/1";
const PREFIX: &str = "cp1:";

// Bind the hint to the joiner's identity and address. A third device cannot
// redirect a copied announcement or recover a usable invitation from it.
fn proof(secret: &str, id: EndpointId, addr: SocketAddr, nonce: &str) -> blake3::Hash {
    let key = blake3::derive_key("Commonplace pairing callback v1", secret.as_bytes());
    blake3::keyed_hash(&key, format!("{id}/{addr}/{nonce}").as_bytes())
}

fn verified_address(
    db: &Shared,
    id: EndpointId,
    mut addrs: impl Iterator<Item = SocketAddr>,
    hint: &str,
) -> Option<SocketAddr> {
    let (nonce, mac) = hint.strip_prefix(PREFIX)?.split_once(':')?;
    let mac = blake3::Hash::from_hex(mac).ok()?;
    let store = db.lock().ok()?;
    let time = now();
    addrs.find(|addr| {
        store
            .invites
            .iter()
            .any(|(secret, (_, expires))| *expires > time && proof(secret, id, *addr, nonce) == mac)
    })
}

pub(super) async fn listen(
    ep: Endpoint,
    db: Shared,
    wake: Arc<Notify>,
    lookup: &MdnsAddressLookup,
) {
    let mut events = lookup.subscribe().await;
    tokio::spawn(async move {
        while let Some(event) = events.next().await {
            let DiscoveryEvent::Discovered {
                endpoint_info: info,
                ..
            } = event
            else {
                continue;
            };
            let Some(hint) = info.data.user_data() else {
                continue;
            };
            let id = info.endpoint_id;
            let Some(addr) =
                verified_address(&db, id, info.data.ip_addrs().copied(), hint.as_ref())
            else {
                continue;
            };
            let (ep, db, wake) = (ep.clone(), db.clone(), wake.clone());
            tokio::spawn(async move {
                let _ = timeout(Duration::from_secs(20), async {
                    let conn = ep
                        .connect(EndpointAddr::new(id).with_ip_addr(addr), ALPN)
                        .await?;
                    respond(&ep, &conn, &db, &wake).await
                })
                .await;
            });
        }
    });
}

struct Announcement<'a>(&'a Endpoint);

impl Drop for Announcement<'_> {
    fn drop(&mut self) {
        // Replace the TXT value explicitly even when this future is cancelled.
        self.0
            .set_user_data_for_address_lookup(Some("".parse().unwrap()));
    }
}

pub(super) async fn dial(
    ep: &Endpoint,
    addr: EndpointAddr,
    secret: &str,
    mut incoming: broadcast::Receiver<Connection>,
) -> Result<Connection> {
    let id = addr.id;
    let direct = ep.connect(addr, PROTOCOL);
    tokio::pin!(direct);
    // Give ordinary LAN pairing a head start. Announce only if needed.
    let mut dialing = true;
    tokio::select! {
        result = &mut direct => match result {
            Ok(conn) => return Ok(conn),
            Err(_) => dialing = false,
        },
        _ = sleep(Duration::from_millis(900)) => {},
    }
    let mut local = addresses(ep);
    local.retain(|a| !a.ip().is_loopback() && !a.ip().is_unspecified());
    local.sort_by_key(|a| !a.is_ipv4());
    let Some(local) = local.first() else {
        if dialing {
            return Ok(direct.await?);
        }
        return Err("No local address for pairing. Check Wi-Fi and try again.".into());
    };
    let nonce = uuid::Uuid::now_v7().simple().to_string();
    let mac = proof(secret, ep.id(), *local, &nonce);
    ep.set_user_data_for_address_lookup(Some(format!("{PREFIX}{nonce}:{mac}").parse()?));
    let _announcement = Announcement(ep);
    loop {
        tokio::select! {
            result = &mut direct, if dialing => match result {
                Ok(conn) => return Ok(conn),
                Err(_) => dialing = false,
            },
            result = incoming.recv() => match result {
                Ok(conn) if conn.remote_id() == id => return Ok(conn),
                Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => return Err("Local networking stopped".into()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Core, storage::Store};
    use iroh::endpoint::presets;
    use serde_json::json;
    use std::sync::Mutex;

    #[test]
    fn request_requires_a_live_invite_and_matching_destination() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let db = Arc::new(Mutex::new(Store::open(tmp.path())?));
        let id = db.lock().unwrap().key.public();
        let secret = "test-secret";
        let addr = "192.0.2.1:22100".parse()?;
        let other = "192.0.2.2:22100".parse()?;
        let hint = format!("{PREFIX}salt:{}", proof(secret, id, addr, "salt"));
        let verify = |id, addr| verified_address(&db, id, [addr].into_iter(), &hint);
        assert_eq!(verify(id, addr), None);
        for until in [now() - 1, now() + 10000] {
            db.lock()
                .unwrap()
                .invites
                .insert(secret.into(), ("space".into(), until));
            assert_eq!(verify(id, addr), (until > now()).then_some(addr));
        }
        assert_eq!(verify(id, other), None);
        assert_eq!(
            verify(iroh::SecretKey::from_bytes(&[1; 32]).public(), addr),
            None
        );
        assert!(!hint.contains(secret));
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires local UDP multicast"]
    async fn pair_when_inviter_drops_inbound_connections() -> Result<()> {
        let laptop = tempfile::tempdir()?;
        let phone = tempfile::tempdir()?;
        let mut store = Store::open(laptop.path())?;
        let ep = Endpoint::builder(presets::Minimal)
            .secret_key(store.key.clone())
            .alpns(vec![PROTOCOL.to_vec()])
            .bind()
            .await?;
        let lookup = MdnsAddressLookup::builder().build(ep.id())?;
        let space = store.config.default.clone();
        let note = store.write("capture", &json!({"body":"From laptop"}))?;
        store.network = "ready".into();
        store.addresses = addresses(&ep);
        let ticket = store.invite(&space)?["ticket"].clone();
        let db = Arc::new(Mutex::new(store));
        listen(ep.clone(), db.clone(), Arc::new(Notify::new()), &lookup).await;
        ep.address_lookup()?.add(lookup);
        let blocked = tokio::spawn(async move {
            while let Some(incoming) = ep.accept().await {
                incoming.ignore();
            }
        });
        let device = Core::open(phone.path())?;
        let joined = device.call(json!({"op":"join","ticket":ticket}));
        assert_eq!(joined["id"], space, "pairing failed: {joined}");
        assert_eq!(device.call(json!({"op":"get","id":note["id"]})), note);
        assert!(db.lock().unwrap().invites.is_empty());
        blocked.abort();
        Ok(())
    }
}
