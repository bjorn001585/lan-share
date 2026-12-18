//! Optional one-hop store and forward. Relays get a routing ID and ciphertext.
//! The private Noise key never leaves its OS key store. The signed inner message
//! is checked against the recipient's own pairing records before insertion.
use crate::{
    chat, chat_db,
    models::WireMessage,
    protocol::Msg,
    security::{digest, key32, random},
    state::AppState,
    util::now_ms,
};
use anyhow::{anyhow, ensure, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use chacha20poly1305::{aead::Aead, KeyInit, XChaCha20Poly1305, XNonce};
use rusqlite::{params, Connection};
use std::sync::Arc;
use zeroize::Zeroizing;
const MAX_MAIL: usize = 7 * 1024 * 1024;
const RETENTION: i64 = 7 * 24 * 60 * 60 * 1000;
fn seal(remote: &[u8; 32], plain: &[u8]) -> Result<String> {
    let mut sender = snow::Builder::new("Noise_N_25519_ChaChaPoly_SHA256".parse()?)
        .prologue(b"lanshare/mail/2")
        .remote_public_key(remote)
        .build_initiator()?;
    let key = Zeroizing::new(random::<32>()?);
    let mut bytes = vec![0; 128];
    let len = sender.write_message(&*key, &mut bytes)?;
    bytes.truncate(len);
    let nonce = random::<24>()?;
    let ciphertext = XChaCha20Poly1305::new((&*key).into())
        .encrypt(XNonce::from_slice(&nonce), plain)
        .map_err(|_| anyhow!("Ошибка шифрования письма"))?;
    bytes.extend(nonce);
    bytes.extend(ciphertext);
    Ok(B64.encode(bytes))
}
fn open(secret: &[u8; 32], encoded: &str) -> Result<Vec<u8>> {
    ensure!(encoded.len() <= MAX_MAIL, "Слишком большое письмо");
    let bytes = B64.decode(encoded)?;
    ensure!(bytes.len() >= 120, "Неполное письмо");
    let mut recv = snow::Builder::new("Noise_N_25519_ChaChaPoly_SHA256".parse()?)
        .prologue(b"lanshare/mail/2")
        .local_private_key(secret)
        .build_responder()?;
    let mut key = Zeroizing::new([0; 128]);
    ensure!(
        recv.read_message(&bytes[..80], &mut *key)? == 32,
        "Неверный ключ письма"
    );
    XChaCha20Poly1305::new_from_slice(&key[..32])
        .unwrap()
        .decrypt(XNonce::from_slice(&bytes[80..104]), &bytes[104..])
        .map_err(|_| anyhow!("Ошибка проверки письма"))
}
pub fn init(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS mailbox(token TEXT PRIMARY KEY,recipient TEXT NOT NULL,body TEXT NOT NULL,expires INTEGER NOT NULL,origin INTEGER NOT NULL,msg TEXT NOT NULL,last_try INTEGER DEFAULT 0);
    CREATE INDEX IF NOT EXISTS mailbox_to ON mailbox(recipient,last_try);")?;
    Ok(())
}
pub fn queue(db: &Connection, peer: &str, m: &WireMessage) -> Result<()> {
    let (noise, _) = crate::security::pin(db, peer)?.ok_or_else(|| anyhow!("Устройство не подтверждено"))?;
    let data = serde_json::to_vec(m)?;
    if data.len() > MAX_MAIL * 3 / 4 - 128 {
        return Ok(());
    } // Large inline media syncs directly.
    let body = seal(&key32(&noise)?, &data)?;
    db.execute(
        "INSERT OR IGNORE INTO mailbox(token,recipient,body,expires,origin,msg) VALUES(?1,?2,?3,?4,1,?5)",
        params![digest(body.as_bytes()), peer, body, now_ms() + RETENTION, m.id],
    )?;
    Ok(())
}
pub fn step(s: &AppState) -> Result<()> {
    let now = now_ms();
    let peers: Vec<_> = s.conns.lock().unwrap().keys().cloned().collect();
    let hosts: Vec<_> = s.vault.willing.lock().unwrap().keys().cloned().collect();
    let db = s.db.lock().unwrap();
    db.execute("DELETE FROM mailbox WHERE expires<=?1 OR (origin=1 AND NOT EXISTS (SELECT 1 FROM chat_messages WHERE id=mailbox.msg))",[now])?;
    if peers.is_empty() {
        return Ok(());
    }
    let mut q = db.prepare(
        "SELECT token,recipient,body,expires,origin FROM mailbox WHERE last_try<?1 ORDER BY last_try LIMIT 6",
    )?;
    let mut rows = q.query([now - 60_000])?;
    while let Some(row) = rows.next()? {
        let token: String = row.get(0)?;
        let recipient: String = row.get(1)?;
        let body: String = row.get(2)?;
        let expires: i64 = row.get(3)?;
        let origin: bool = row.get(4)?;
        let packet = Msg::Mail {
            recipient: recipient.clone(),
            body,
            expires,
        };
        if !peers.contains(&recipient) && (!origin || hosts.is_empty()) {
            continue;
        }
        if peers.contains(&recipient) {
            let _ = s.send_to(&recipient, packet);
        } else if origin {
            for p in hosts.iter().take(2) {
                let _ = s.send_to(p, packet.clone());
            }
        }
        db.execute("UPDATE mailbox SET last_try=?1 WHERE token=?2", params![now, token])?;
    }
    Ok(())
}
pub fn deliver(s: &Arc<AppState>, peer: &str, recipient: String, body: String, expires: i64) -> Result<()> {
    let now = now_ms();
    ensure!(
        body.len() <= MAX_MAIL
            && expires > now
            && expires <= now + RETENTION + 300_000
            && uuid::Uuid::parse_str(&recipient).is_ok(),
        "Неверный формат"
    );
    let token = digest(body.as_bytes());
    if recipient != s.device_id {
        let cfg = s.settings();
        if !cfg.host_replicas || !s.is_trusted(&recipient) || recipient == peer {
            return Ok(());
        }
        let _guard = s.vault.writes.lock().unwrap();
        if fs2::available_space(&s.vault.root)? < crate::vault::RESERVE + body.len() as u64 {
            return Ok(());
        }
        let db = s.db.lock().unwrap();
        let quota = (cfg.replica_gib as u64) << 30;
        if crate::vault::usage(&db)?.1 + body.len() as u64 <= quota {
            db.execute(
                "INSERT OR IGNORE INTO mailbox(token,recipient,body,expires,origin,msg) VALUES(?1,?2,?3,?4,0,'')",
                params![token, recipient, body, expires],
            )?;
        }
    } else {
        let m: WireMessage = serde_json::from_slice(&open(&s.identity.noise, &body)?)?;
        let author = m.author_id.clone();
        ensure!(
            s.is_trusted(&author) && m.chat_id == chat::dm_id(&s.device_id, &author),
            "Неизвестный автор"
        );
        let id = m.id.clone();
        let signature = m.signature.clone();
        chat::on_messages(s, &author, m.chat_id.clone(), vec![m]);
        let ok = chat_db::get_message(&s.db.lock().unwrap(), &id)?
            .is_some_and(|row| !signature.is_empty() && row.wire.signature == signature);
        if ok {
            s.send_to(peer, Msg::MailAck { token })?;
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_recipient_can_read() -> Result<()> {
        let keys = snow::Builder::new("Noise_N_25519_ChaChaPoly_SHA256".parse()?).generate_keypair()?;
        let data = vec![32; 140000];
        let body = seal(&keys.public.try_into().unwrap(), &data)?;
        let secret = keys.private.try_into().unwrap();
        assert_eq!(open(&secret, &body)?, data);
        assert!(open(&[7; 32], &body).is_err());
        let mut tampered = B64.decode(body)?;
        tampered[300] ^= 1;
        assert!(open(&secret, &B64.encode(tampered)).is_err());
        Ok(())
    }
}
