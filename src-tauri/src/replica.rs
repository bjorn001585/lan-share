//! Pull-only replication with expiring location advertisements. A transfer
//! requests a bounded number of blocks and can resume from any paired holder.
use crate::{protocol::Msg, state::AppState, transfer, vault};
use anyhow::Result;
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use rusqlite::Connection;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};
const TTL: Duration = Duration::from_secs(45);
fn local(db: &Connection) -> Result<HashSet<String>> {
    let mut stmt = db.prepare("SELECT hash FROM vault_blocks")?;
    let rows = stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}
pub fn holders(s: &AppState) -> HashMap<String, Vec<String>> {
    let online: HashSet<_> = s.conns.lock().unwrap().keys().cloned().collect();
    let mut map = HashMap::<String, Vec<String>>::new();
    let mut locations = s.vault.locations.lock().unwrap();
    locations.retain(|(h, p), t| {
        if t.elapsed() > TTL || !online.contains(p) {
            return false;
        }
        map.entry(h.clone()).or_default().push(p.clone());
        true
    });
    map
}
pub fn forget_locations(s: &AppState, id: &str) {
    s.vault.locations.lock().unwrap().retain(|(_, peer), _| peer != id);
    s.vault.willing.lock().unwrap().remove(id);
    s.vault.inflight.lock().unwrap().retain(|_, (peer, _)| peer != id);
}
fn ask(s: &AppState, h: &str, p: &str) {
    let mut pending = s.vault.inflight.lock().unwrap();
    if pending.len() >= 8 || pending.contains_key(h) {
        return;
    }
    if s.send_to(p, Msg::Need { hash: h.into() }).is_ok() {
        pending.insert(h.into(), (p.into(), Instant::now()));
    }
}
pub fn receive(s: &Arc<AppState>, peer: &str, msg: Msg) {
    match msg {
        Msg::Capacity { available } => {
            let mut hosts = s.vault.willing.lock().unwrap();
            if available {
                hosts.insert(peer.into(), Instant::now());
            } else {
                hosts.remove(peer);
            }
        }
        Msg::Lost { hashes } if hashes.len() <= 4096 => {
            let mut map = s.vault.locations.lock().unwrap();
            for hash in hashes {
                map.remove(&(hash, peer.into()));
            }
        }
        Msg::Have { hashes } if hashes.len() <= 4096 => {
            let mut loc = s.vault.locations.lock().unwrap();
            for h in hashes {
                if vault::valid_hash(&h) && (loc.len() < 500_000 || loc.contains_key(&(h.clone(), peer.into()))) {
                    loc.insert((h, peer.into()), Instant::now());
                }
            }
        }
        Msg::Replicate { hash } if s.settings().host_replicas && vault::valid_hash(&hash) => {
            if s.vault.root.join(&hash).is_file() {
                let _ = s.send_to(peer, Msg::Have { hashes: vec![hash] });
            } else {
                ask(s, &hash, peer)
            }
        }
        Msg::Need { hash } if vault::valid_hash(&hash) => {
            if let Ok(b) = s.vault.read(&hash) {
                let _ = s.send_to(
                    peer,
                    Msg::Block {
                        hash,
                        data: B64.encode(b),
                    },
                );
            }
        }
        Msg::Block { hash, data } if vault::valid_hash(&hash) && data.len() <= (vault::BLOCK + 40).div_ceil(3) * 4 => {
            let expected = s
                .vault
                .inflight
                .lock()
                .unwrap()
                .get(&hash)
                .is_some_and(|(p, _)| p == peer);
            if !expected {
                return;
            }
            let result = B64
                .decode(data)
                .map_err(anyhow::Error::from)
                .and_then(|b| vault::put(s, &hash, &b));
            s.vault.inflight.lock().unwrap().remove(&hash);
            if let Err(e) = result {
                s.vault.locations.lock().unwrap().remove(&(hash, peer.into()));
                *s.vault.error.lock().unwrap() = Some(e.to_string());
            } else {
                s.broadcast_to_connected(Msg::Have { hashes: vec![hash] });
            }
        }
        _ => {}
    }
}
pub(crate) fn maintain(s: &AppState, tick: usize) -> Result<()> {
    let cfg = s.settings();
    if tick % 40 != 0
        && tick % 25 != 0
        && s.conns.lock().unwrap().is_empty()
        && !s
            .transfers
            .lock()
            .unwrap()
            .values()
            .any(|t| t.snapshot().status == "active")
    {
        return Ok(());
    }
    let mut here = local(&s.db.lock().unwrap())?;
    if tick % 40 == 0 {
        let mut bad = Vec::new();
        for h in &here {
            if !s.vault.root.join(h).is_file() {
                bad.push(h.clone())
            }
        }
        let scan = {
            let db = s.db.lock().unwrap();
            let mut q = db.prepare("SELECT hash FROM vault_blocks ORDER BY touched LIMIT 8")?;
            let hashes = q
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            hashes
        };
        for h in scan {
            if s.vault.read(&h).is_err() {
                bad.push(h)
            } else {
                s.db.lock().unwrap().execute(
                    "UPDATE vault_blocks SET touched=?1 WHERE hash=?2",
                    rusqlite::params![crate::util::now_ms(), h],
                )?;
            }
        }
        for part in bad.chunks(4096) {
            s.broadcast_to_connected(Msg::Lost { hashes: part.to_vec() });
        }
        for h in bad {
            here.remove(&h);
            s.db.lock()
                .unwrap()
                .execute("DELETE FROM vault_blocks WHERE hash=?1", [&h])?;
            if vault::valid_hash(&h) {
                let _ = std::fs::remove_file(s.vault.root.join(h));
            }
        }
        let space = fs2::available_space(&s.vault.root)?;
        let foreign = vault::usage(&s.db.lock().unwrap())?.1;
        s.broadcast_to_connected(Msg::Capacity {
            available: space > vault::RESERVE + vault::BLOCK as u64 + 40
                && cfg.host_replicas
                && foreign + vault::BLOCK as u64 + 40 <= u64::from(cfg.replica_gib) << 30,
        });
        for part in here.iter().cloned().collect::<Vec<_>>().chunks(4096) {
            s.broadcast_to_connected(Msg::Have { hashes: part.to_vec() })
        }
    }
    if tick % 25 == 0 {
        crate::mailbox::step(s)?;
    }
    let sources = holders(s);
    let mut hosts = s.vault.willing.lock().unwrap();
    hosts.retain(|p, t| t.elapsed() < TTL && s.is_connected(p));
    let mut peers: Vec<_> = hosts.keys().cloned().collect();
    peers.sort();
    drop(hosts);
    s.vault
        .inflight
        .lock()
        .unwrap()
        .retain(|_, (peer, t)| s.is_connected(peer) && t.elapsed() < Duration::from_secs(8));
    let mut offered = 0;
    let refs: Vec<String> = {
        let db = s.db.lock().unwrap();
        let mut query =
            db.prepare("SELECT DISTINCT hash FROM vault_refs WHERE id NOT IN (SELECT id FROM paused_files)")?;
        let rows = query.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        rows
    };
    for (index, h) in refs
        .iter()
        .enumerate()
        .cycle()
        .skip((tick * 8) % refs.len().max(1))
        .take(refs.len())
    {
        let available = sources.get(h).map(Vec::as_slice).unwrap_or_default();
        if !here.contains(h) {
            if !available.is_empty() {
                ask(s, h, &available[(index + tick / 8) % available.len()]);
            }
        } else if !peers.is_empty() && available.len() + 1 < (cfg.copies as usize) && offered < 8 {
            let start = (index + tick / 40) % peers.len();
            if let Some(p) = peers
                .iter()
                .cycle()
                .skip(start)
                .take(peers.len())
                .find(|p| !available.contains(p))
            {
                if s.send_to(p, Msg::Replicate { hash: h.clone() }).is_ok() {
                    offered += 1;
                }
            }
        }
    }
    transfer::update_downloads(s, &here)?;
    Ok(())
}
pub async fn run(s: Arc<AppState>) {
    let mut tick = 0usize;
    loop {
        let st = s.clone();
        let result = tokio::task::spawn_blocking(move || maintain(&st, tick)).await;
        match result {
            Ok(Ok(())) => {}
            Ok(Err(e)) => *s.vault.error.lock().unwrap() = Some(e.to_string()),
            Err(e) => *s.vault.error.lock().unwrap() = Some(e.to_string()),
        }
        tick = tick.wrapping_add(1);
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}
