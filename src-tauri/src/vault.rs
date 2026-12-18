//! Block store. Manifests including the file key stay inside SQLCipher and
//! authenticated messages. Storage peers only see random-looking ciphertext.
use crate::{
    security::{digest, key32, random},
    state::AppState,
    util::{now_ms, sanitize_file_name},
};
use anyhow::{anyhow, ensure, Result};
use chacha20poly1305::{
    aead::{Aead, Payload},
    KeyInit, XChaCha20Poly1305, XNonce,
};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    time::Instant,
};
use tauri::Emitter;
pub const BLOCK: usize = 1024 * 1024;
const MAX_BLOCKS: usize = 65536;
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Manifest {
    pub key: String,
    pub size: u64,
    pub blocks: Vec<String>,
}
pub fn valid_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}
impl Manifest {
    pub fn valid(&self) -> bool {
        self.size <= (MAX_BLOCKS * BLOCK) as u64
            && self.blocks.len() == self.size.div_ceil(BLOCK as u64) as usize
            && valid_hash(&self.key)
            && self.blocks.iter().all(|s| valid_hash(s))
    }
    pub fn id(&self) -> String {
        digest(&serde_json::to_vec(self).expect("manifest"))
    }
    pub fn len(&self, i: usize) -> usize {
        (self.size as usize - i * BLOCK).min(BLOCK)
    }
    fn aad(&self, i: usize) -> [u8; 16] {
        let mut a = [0; 16];
        a[..8].copy_from_slice(&self.size.to_be_bytes());
        a[8..].copy_from_slice(&(i as u64).to_be_bytes());
        a
    }
    fn cipher(&self) -> Result<XChaCha20Poly1305> {
        Ok(XChaCha20Poly1305::new(&key32(&self.key)?.into()))
    }
    pub fn decrypt(&self, i: usize, bytes: &[u8]) -> Result<Vec<u8>> {
        ensure!(
            i < self.blocks.len() && bytes.len() == self.len(i) + 40 && digest(bytes) == self.blocks[i],
            "Повреждён блок"
        );
        self.cipher()?
            .decrypt(
                XNonce::from_slice(&bytes[..24]),
                Payload {
                    msg: &bytes[24..],
                    aad: &self.aad(i),
                },
            )
            .map_err(|_| anyhow!("Проверка подлинности блока не пройдена"))
    }
}
#[derive(Clone, Serialize)]
pub struct Job {
    pub id: String,
    pub name: String,
    pub phase: String,
    pub done: u64,
    pub total: u64,
}
#[derive(Serialize)]
pub struct FileInfo {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub local: usize,
    pub blocks: usize,
    pub copies: usize,
    pub confirmed: usize,
    pub paused: bool,
}
#[derive(Serialize)]
pub struct Report {
    pub files: Vec<FileInfo>,
    pub jobs: Vec<Job>,
    pub used: u64,
    pub foreign: u64,
    pub free: u64,
    pub root: String,
    pub fingerprint: String,
    pub peers: usize,
    pub error: Option<String>,
}
pub struct Vault {
    pub root: PathBuf,
    pub jobs: Mutex<HashMap<String, Job>>,
    pub locations: Mutex<HashMap<(String, String), Instant>>,
    pub inflight: Mutex<HashMap<String, (String, Instant)>>,
    pub willing: Mutex<HashMap<String, Instant>>,
    pub error: Mutex<Option<String>>,
    pub writes: Mutex<()>,
}
impl Vault {
    pub fn new(parent: &Path, db: &Connection) -> Result<Self> {
        let root = parent.join("vault-v2").join("blocks");
        fs::create_dir_all(&root)?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS vault_files(id TEXT PRIMARY KEY,name TEXT NOT NULL,manifest TEXT NOT NULL,created INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS paused_files(id TEXT PRIMARY KEY);
        CREATE TABLE IF NOT EXISTS vault_blocks(hash TEXT PRIMARY KEY,size INTEGER NOT NULL,foreign_copy INTEGER NOT NULL, touched INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS vault_refs(id TEXT,hash TEXT,PRIMARY KEY(id,hash));
        CREATE INDEX IF NOT EXISTS vault_hash ON vault_refs(hash);
        CREATE TABLE IF NOT EXISTS downloads(id TEXT PRIMARY KEY,peer TEXT,name TEXT,manifest TEXT,chat TEXT,msg TEXT);
        UPDATE chat_messages SET file_state='failed' WHERE file_state IN ('requested','accepted','offered');")?;
        Ok(Self {
            root,
            jobs: Mutex::default(),
            locations: Mutex::default(),
            inflight: Mutex::default(),
            willing: Mutex::default(),
            error: Mutex::default(),
            writes: Mutex::default(),
        })
    }
    pub fn read(&self, hash: &str) -> Result<Vec<u8>> {
        ensure!(valid_hash(hash), "Неверный хеш блока");
        let mut b = Vec::new();
        fs::File::open(self.root.join(hash))?
            .take((BLOCK + 41) as u64)
            .read_to_end(&mut b)?;
        ensure!(b.len() <= BLOCK + 40 && digest(&b) == hash, "Повреждён блок");
        Ok(b)
    }
    fn write(&self, hash: &str, b: &[u8]) -> Result<()> {
        ensure!(
            valid_hash(hash) && b.len() <= BLOCK + 40 && b.len() > 40 && digest(b) == hash,
            "Повреждён блок"
        );
        let tmp = self.root.join(format!("{}.part", uuid::Uuid::new_v4()));
        let result = (|| -> Result<()> {
            let mut file = fs::File::create_new(&tmp)?;
            file.write_all(b)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&tmp, self.root.join(hash))?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }
    fn encrypt(&self, path: &Path, mut progress: impl FnMut(u64, u64)) -> Result<Manifest> {
        let mut f = fs::File::open(path)?;
        let meta = f.metadata()?;
        ensure!(
            meta.is_file() && meta.len() <= (MAX_BLOCKS * BLOCK) as u64,
            "Выберите файл до 64 ГиБ"
        );
        reserve_space(&self.root, meta.len() + meta.len().div_ceil(BLOCK as u64) * 40)?;
        let mut m = Manifest {
            key: hex::encode(random::<32>()?),
            size: meta.len(),
            blocks: vec![],
        };
        let cipher = m.cipher()?;
        let mut buf = vec![0; BLOCK];
        let mut done = 0;
        progress(0, m.size);
        let result = (|| -> Result<()> {
            while done < m.size {
                let i = m.blocks.len();
                let len = m.len(i);
                f.read_exact(&mut buf[..len])?;
                let nonce = random::<24>()?;
                let mut bytes = nonce.to_vec();
                bytes.extend(
                    cipher
                        .encrypt(
                            XNonce::from_slice(&nonce),
                            Payload {
                                msg: &buf[..len],
                                aad: &m.aad(i),
                            },
                        )
                        .map_err(|_| anyhow!("Ошибка шифрования"))?,
                );
                let hash = digest(&bytes);
                self.write(&hash, &bytes)?;
                m.blocks.push(hash);
                done += len as u64;
                progress(done, m.size);
            }
            ensure!(
                f.metadata()?.len() == m.size && f.metadata()?.modified().ok() == meta.modified().ok(),
                "Исходный файл изменился во время шифрования"
            );
            Ok(())
        })();
        if result.is_err() {
            for hash in &m.blocks {
                let _ = fs::remove_file(self.root.join(hash));
            }
        }
        result?;
        Ok(m)
    }
}
pub fn track<T>(
    s: &AppState,
    name: &str,
    phase: &str,
    work: impl FnOnce(&mut dyn FnMut(u64, u64)) -> Result<T>,
) -> Result<T> {
    let id = uuid::Uuid::new_v4().to_string();
    let mut last = None;
    let result = work(&mut |done, total| {
        if done != total && last.is_some_and(|t: Instant| t.elapsed().as_millis() < 100) {
            return;
        }
        last = Some(Instant::now());
        let job = Job {
            id: id.clone(),
            name: name.into(),
            phase: phase.into(),
            done,
            total,
        };
        s.vault.jobs.lock().unwrap().insert(id.clone(), job.clone());
        let _ = s.app.emit("vault-progress", job);
    });
    s.vault.jobs.lock().unwrap().remove(&id);
    let _ = s.app.emit("vault-finished", &id);
    result
}
pub const RESERVE: u64 = 512 * 1024 * 1024;
fn reserve_space(path: &Path, bytes: u64) -> Result<()> {
    ensure!(
        fs2::available_space(path)? >= bytes.saturating_add(RESERVE),
        "Недостаточно места. После записи должно оставаться не менее 512 МиБ"
    );
    Ok(())
}
pub fn register(db: &Connection, name: &str, m: &Manifest, complete: bool) -> Result<()> {
    ensure!(m.valid(), "Некорректное описание файла");
    let id = m.id();
    let tx = db.unchecked_transaction()?;
    tx.execute("DELETE FROM paused_files WHERE id=?1", [&id])?;
    tx.execute(
        "INSERT OR IGNORE INTO vault_files VALUES(?1,?2,?3,?4)",
        params![id, name, serde_json::to_string(m)?, now_ms()],
    )?;
    for (i, h) in m.blocks.iter().enumerate() {
        tx.execute("INSERT OR IGNORE INTO vault_refs VALUES(?1,?2)", params![id, h])?;
        if complete {
            tx.execute(
                "INSERT OR REPLACE INTO vault_blocks VALUES(?1,?2,0,?3)",
                params![h, m.len(i) + 40, now_ms()],
            )?;
        } else {
            tx.execute("UPDATE vault_blocks SET foreign_copy=0 WHERE hash=?1", [h])?;
        }
    }
    tx.commit()?;
    Ok(())
}
pub fn import(s: &AppState, path: &Path) -> Result<(String, Manifest)> {
    let name = sanitize_file_name(&path.file_name().ok_or_else(|| anyhow!("Нет имени"))?.to_string_lossy());
    let m = track(s, &name, "Шифрование", |progress| {
        s.vault.encrypt(path, progress)
    })?;
    let saved = register(&s.db.lock().unwrap(), &name, &m, true);
    if let Err(e) = saved {
        for hash in &m.blocks {
            let _ = fs::remove_file(s.vault.root.join(hash));
        }
        return Err(e);
    }
    for chunk in m.blocks.chunks(4096) {
        s.broadcast_to_connected(crate::protocol::Msg::Have { hashes: chunk.to_vec() });
    }
    Ok((name, m))
}
pub fn put(s: &AppState, hash: &str, bytes: &[u8]) -> Result<()> {
    let _guard = s.vault.writes.lock().unwrap();
    let foreign =
        !s.db
            .lock()
            .unwrap()
            .query_row("SELECT EXISTS(SELECT 1 FROM vault_refs WHERE hash=?1)", [hash], |r| {
                r.get::<_, bool>(0)
            })?;
    if foreign {
        let cfg = s.settings();
        let quota = cfg.replica_gib as u64 * 1024 * 1024 * 1024;
        let used = usage(&s.db.lock().unwrap())?.1;
        ensure!(
            cfg.host_replicas && used + bytes.len() as u64 <= quota,
            "Нет места для резервной копии"
        );
    }
    reserve_space(&s.vault.root, bytes.len() as u64)?;
    s.vault.write(hash, bytes)?;
    s.db.lock().unwrap().execute(
        "INSERT OR REPLACE INTO vault_blocks VALUES(?1,?2,?3,?4)",
        params![hash, bytes.len(), foreign, now_ms()],
    )?;
    Ok(())
}
pub fn export(s: &AppState, name: &str, m: &Manifest) -> Result<PathBuf> {
    export_checked(s, name, m, None)
}
pub fn export_checked(
    s: &AppState,
    name: &str,
    m: &Manifest,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<PathBuf> {
    let cancelled = || cancel.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::SeqCst));
    let settings = s.settings();
    let dir = PathBuf::from(settings.download_dir);
    fs::create_dir_all(&dir)?;
    reserve_space(&dir, m.size)?;
    let path = s.reserve_path(&dir, &sanitize_file_name(name), settings.overwrite_existing);
    let tmp = dir.join(format!(".{}.part", uuid::Uuid::new_v4()));
    let result = track(s, name, "Расшифровка и проверка", |progress| {
        let mut f = fs::File::create_new(&tmp)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(fs::Permissions::from_mode(0o600))?;
        }
        let mut done = 0;
        progress(0, m.size);
        for (i, h) in m.blocks.iter().enumerate() {
            ensure!(!cancelled(), "Отменено");
            let bytes = s.vault.read(h)?;
            let plain = m.decrypt(i, &bytes)?;
            f.write_all(&plain)?;
            done += plain.len() as u64;
            progress(done, m.size);
        }
        ensure!(done == m.size, "Некорректный размер");
        f.sync_all()?;
        drop(f);
        ensure!(!cancelled(), "Отменено");
        if settings.overwrite_existing {
            fs::rename(&tmp, &path)?;
        } else {
            fs::hard_link(&tmp, &path)?;
            fs::remove_file(&tmp)?;
        }
        Ok(path.clone())
    });
    s.release_path(&path);
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
pub fn usage(db: &Connection) -> Result<(u64, u64)> {
    Ok(db.query_row("SELECT coalesce(sum(size),0)+(SELECT coalesce(sum(length(body)),0) FROM mailbox WHERE origin=0),coalesce(sum(size*foreign_copy),0)+(SELECT coalesce(sum(length(body)),0) FROM mailbox WHERE origin=0) FROM vault_blocks",[],|r|Ok((r.get(0)?,r.get(1)?)))?)
}
pub fn files(db: &Connection) -> Result<Vec<(String, String, Manifest)>> {
    let mut stmt = db.prepare("SELECT id,name,manifest FROM vault_files ORDER BY created DESC")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?)))?;
    rows.map(|r| {
        let (id, name, m) = r?;
        Ok((id, name, serde_json::from_str(&m)?))
    })
    .collect()
}
pub fn report(s: &AppState) -> Result<Report> {
    let cfg = s.settings();
    let ((used, foreign), items) = {
        let db = s.db.lock().unwrap();
        (usage(&db)?, files(&db)?)
    };
    let holders = crate::replica::holders(s);
    let paused =
        s.db.lock()
            .unwrap()
            .prepare("SELECT id FROM paused_files")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<std::collections::HashSet<_>>>()?;
    let mut files = vec![];
    for (id, name, m) in items {
        let mut local = 0;
        let mut copies = usize::MAX;
        let mut confirmed = 0;
        for h in &m.blocks {
            let here = usize::from(s.vault.root.join(h).is_file());
            local += here;
            let n = here + holders.get(h).map_or(0, Vec::len);
            copies = copies.min(n);
            if n >= cfg.copies as usize {
                confirmed += 1;
            }
        }
        if m.blocks.is_empty() {
            copies = 1
        }
        files.push(FileInfo {
            paused: paused.contains(&id),
            id,
            name,
            size: m.size,
            local,
            blocks: m.blocks.len(),
            copies,
            confirmed,
        });
    }
    Ok(Report {
        files,
        jobs: s.vault.jobs.lock().unwrap().values().cloned().collect(),
        used,
        foreign,
        root: s.vault.root.display().to_string(),
        free: fs2::available_space(&s.vault.root)?,
        fingerprint: s.identity.public.clone(),
        peers: s.vault.willing.lock().unwrap().len(),
        error: s.vault.error.lock().unwrap().clone(),
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn immutable_authenticated_blocks() -> Result<()> {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let db = Connection::open_in_memory()?;
        crate::db::init(&db)?;
        let v = Vault::new(&root, &db)?;
        let file = root.join("sample");
        let original = vec![42; BLOCK + 27];
        fs::write(&file, &original)?;
        let m = v.encrypt(&file, |_, _| {})?;
        register(&db, "sample", &m, true)?;
        fs::remove_file(&file)?;
        let mut data = vec![];
        for (i, h) in m.blocks.iter().enumerate() {
            let mut b = v.read(h)?;
            data.extend(m.decrypt(i, &b)?);
            b[25] ^= 1;
            assert!(m.decrypt(i, &b).is_err());
        }
        assert_eq!(data, original);
        assert_eq!(usage(&db)?.0, m.size + 80);
        let mut wrong = m.clone();
        wrong.key = hex::encode([0; 32]);
        assert!(wrong.decrypt(0, &v.read(&m.blocks[0])?).is_err());
        assert!(v.read("../sample").is_err());
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
