//! Persistent device secrets and the one-way migration from legacy SQLite.
use crate::models::Profile;
use anyhow::{bail, ensure, Context, Result};
use openssl::{
    pkey::{Id, PKey, Private, Public},
    sign::{Signer, Verifier},
};
use rusqlite::{Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use std::{fs, io::Read, path::Path};
use zeroize::Zeroizing;

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut b = [0; N];
    openssl::rand::rand_bytes(&mut b)?;
    Ok(b)
}
pub fn digest(b: &[u8]) -> String {
    hex::encode(Sha256::digest(b))
}
pub fn key32(s: &str) -> Result<[u8; 32]> {
    let mut key = [0; 32];
    hex::decode_to_slice(s, &mut key)?;
    Ok(key)
}
pub struct Identity {
    pub noise: Zeroizing<[u8; 32]>,
    signing: PKey<Private>,
    pub public: String,
}
impl Identity {
    pub fn from_master(master: &[u8]) -> Result<Self> {
        ensure!(master.len() == 32, "Неверная длина ключа");
        let noise = derive(master, b"noise");
        let signing = PKey::private_key_from_raw_bytes(&*derive(master, b"sign"), Id::ED25519)?;
        let public = hex::encode(signing.raw_public_key()?);
        Ok(Self { noise, signing, public })
    }
    pub fn sign(&self, data: &[u8]) -> Result<String> {
        Ok(hex::encode(
            Signer::new_without_digest(&self.signing)?.sign_oneshot_to_vec(data)?,
        ))
    }
}
pub fn verify(public: &str, data: &[u8], signature: &str) -> Result<()> {
    let key: PKey<Public> = PKey::public_key_from_raw_bytes(&key32(public)?, Id::ED25519)?;
    ensure!(
        signature.len() == 128 && Verifier::new_without_digest(&key)?.verify_oneshot(&hex::decode(signature)?, data)?,
        "Неверная подпись"
    );
    Ok(())
}
fn derive(master: &[u8], purpose: &[u8]) -> Zeroizing<[u8; 32]> {
    Zeroizing::new(
        Sha256::new()
            .chain_update(b"lan-share/v2/")
            .chain_update(purpose)
            .chain_update(master)
            .finalize()
            .into(),
    )
}
fn plaintext(path: &Path) -> Result<bool> {
    let mut header = [0; 16];
    if !path.try_exists()? || path.metadata()?.len() == 0 {
        return Ok(false);
    }
    fs::File::open(path)?.read_exact(&mut header)?;
    Ok(&header == b"SQLite format 3\0")
}
pub fn unlock(path: &Path) -> Result<(Identity, Connection)> {
    let entry = keyring::Entry::new("com.lanshare.desktop", "device-master-v2")?;
    let master = match entry.get_secret() {
        Ok(v) => Zeroizing::new(v),
        Err(keyring::Error::NoEntry) => {
            ensure!(
                !path.try_exists()? || path.metadata()?.len() == 0 || plaintext(path)?,
                "Ключ базы отсутствует в хранилище ОС. Восстановите ключ устройства."
            );
            let bytes = Zeroizing::new(random::<32>()?.to_vec());
            entry.set_secret(&bytes)?;
            ensure!(
                Zeroizing::new(entry.get_secret()?) == bytes,
                "Не удалось проверить сохранение ключа"
            );
            bytes
        }
        Err(e) => return Err(e).context("Разблокируйте хранилище ключей ОС"),
    };
    let identity = Identity::from_master(&master)?;
    let conn = open_encrypted(path, &derive(&master, b"database"))?;
    Ok((identity, conn))
}
fn keyed(path: &Path, key: &[u8; 32]) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.execute_batch(&format!(
        "PRAGMA key=\"x'{}'\"; PRAGMA temp_store=MEMORY;",
        hex::encode(key)
    ))?;
    let version: String = conn.query_row("PRAGMA cipher_version", [], |r| r.get(0))?;
    ensure!(!version.is_empty(), "SQLCipher недоступен");
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))?;
    Ok(conn)
}
pub fn open_encrypted(path: &Path, key: &[u8; 32]) -> Result<Connection> {
    if plaintext(path)? {
        let temp = path.with_extension(format!("{}.encrypted", uuid::Uuid::new_v4()));
        let result = (|| -> Result<()> {
            let src = Connection::open(path)?;
            let mode: String = src.query_row("PRAGMA journal_mode=DELETE", [], |r| r.get(0))?;
            ensure!(mode == "delete", "Закройте другие окна приложения для переноса истории");
            src.execute_batch("PRAGMA temp_store=MEMORY; PRAGMA locking_mode=EXCLUSIVE;")?;
            src.execute(
                &format!("ATTACH DATABASE ?1 AS secured KEY \"x'{}'\"", hex::encode(key)),
                [temp.to_string_lossy().as_ref()],
            )?;
            src.query_row("SELECT sqlcipher_export('secured')", [], |_| Ok(()))?;
            src.execute_batch("DETACH DATABASE secured")?;
            let check = keyed(&temp, key)?;
            let integrity: String = check.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
            ensure!(
                integrity == "ok" && !plaintext(&temp)?,
                "Ошибка проверки базы после переноса"
            );
            let tables = src
                .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")?
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for table in tables {
                let sql = format!("SELECT count(*) FROM \"{}\"", table.replace('"', "\"\""));
                let count = |db: &Connection| db.query_row(&sql, [], |r| r.get::<_, i64>(0));
                ensure!(count(&src)? == count(&check)?, "Неполный перенос истории");
            }
            drop(check);
            drop(src);
            fs::rename(&temp, path)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result.context("Перенос истории в SQLCipher")?;
    }
    keyed(path, key)
}

pub fn pin(db: &Connection, id: &str) -> Result<Option<(String, String)>> {
    Ok(db
        .query_row("SELECT noise,signing FROM device_keys WHERE id=?1", [id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()?)
}
pub fn remember(db: &Connection, p: &Profile, ip: &str, port: u16, noise: &str, signing: &str) -> Result<()> {
    let tx = db.unchecked_transaction()?;
    if let Some(old) = pin(&tx, &p.device_id)? {
        if old.0 != noise || old.1 != signing {
            bail!("Ключ устройства изменился")
        }
    }
    tx.execute(
        "INSERT OR IGNORE INTO device_keys(id,noise,signing) VALUES(?1,?2,?3)",
        [&p.device_id, noise, signing],
    )?;
    ensure!(
        pin(&tx, &p.device_id)?.is_some_and(|x| x.0 == noise && x.1 == signing),
        "Этот ключ уже привязан к другому устройству"
    );
    crate::db::upsert_trusted(&tx, p, ip, port)?;
    tx.commit()?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migration_and_wrong_key() -> Result<()> {
        let path = std::env::temp_dir().join(format!("{}.db", uuid::Uuid::new_v4()));
        Connection::open(&path)?
            .execute_batch("CREATE TABLE history(body TEXT); INSERT INTO history VALUES('secret message')")?;
        let db = open_encrypted(&path, &[1; 32])?;
        assert_eq!(
            db.query_row("SELECT body FROM history", [], |r| r.get::<_, String>(0))?,
            "secret message"
        );
        drop(db);
        assert!(!plaintext(&path)?);
        assert!(open_encrypted(&path, &[2; 32]).is_err());
        fs::remove_file(path)?;
        Ok(())
    }
    #[test]
    fn signature_rejects_changes() -> Result<()> {
        let id = Identity::from_master(&[3; 32])?;
        let sig = id.sign(b"original")?;
        verify(&id.public, b"original", &sig)?;
        assert!(verify(&id.public, b"changed", &sig).is_err());
        Ok(())
    }
}
