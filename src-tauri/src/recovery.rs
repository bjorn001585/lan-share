//! Portable encrypted index. It does not contain device credentials, chat
//! history or file content. Restore still requires available storage peers.
use crate::{
    security::random,
    state::AppState,
    vault::{self, Manifest},
};
use anyhow::{anyhow, ensure, Result};
use chacha20poly1305::{aead::Aead, KeyInit, XChaCha20Poly1305, XNonce};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
};
use zeroize::Zeroizing;
const MAGIC: &[u8] = b"LANIDX02";
const LIMIT: usize = 64 * 1024 * 1024;
type Index = Vec<(String, String, Manifest)>;
fn new_code() -> Result<String> {
    // 48 independent decimal digits (~159 bits); reject biased byte values.
    let mut s = String::new();
    while s.len() < 48 {
        for byte in random::<64>()? {
            if byte < 250 {
                s.push((b'0' + byte % 10) as char);
            }
            if s.len() == 48 {
                break;
            }
        }
    }
    Ok(s)
}
fn cipher(code: &str) -> Result<XChaCha20Poly1305> {
    let digits = Zeroizing::new(
        code.chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .collect::<String>(),
    );
    ensure!(
        digits.len() == 48 && digits.bytes().all(|c| c.is_ascii_digit()),
        "Нужны все 48 цифр кода восстановления"
    );
    let key = Sha256::new()
        .chain_update(MAGIC)
        .chain_update(digits.as_bytes())
        .finalize();
    Ok(XChaCha20Poly1305::new(&key))
}
fn encode(rows: &Index, code: &str) -> Result<Vec<u8>> {
    let nonce = random::<24>()?;
    let mut data = MAGIC.to_vec();
    data.extend(nonce);
    let plain = Zeroizing::new(serde_json::to_vec(rows)?);
    ensure!(plain.len() + 48 <= LIMIT, "Индекс слишком велик");
    data.extend(
        cipher(code)?
            .encrypt(XNonce::from_slice(&nonce), plain.as_slice())
            .map_err(|_| anyhow!("Ошибка шифрования индекса"))?,
    );
    Ok(data)
}
fn decode(data: &[u8], code: &str) -> Result<Index> {
    ensure!(
        data.starts_with(MAGIC) && (48..=LIMIT).contains(&data.len()),
        "Неверный формат индекса"
    );
    let plain = Zeroizing::new(
        cipher(code)?
            .decrypt(XNonce::from_slice(&data[8..32]), &data[32..])
            .map_err(|_| anyhow!("Неверный код или повреждённый индекс"))?,
    );
    let rows: Index = serde_json::from_slice(&plain)?;
    ensure!(
        rows.iter().all(|(id, _, m)| m.valid() && m.id() == *id),
        "Неверный манифест"
    );
    Ok(rows)
}
pub fn backup(s: &AppState) -> Result<(String, String)> {
    let items = vault::files(&s.db.lock().unwrap())?;
    ensure!(!items.is_empty(), "Хранилище пусто");
    let code = new_code()?;
    let bytes = encode(&items, &code)?;
    let dir = std::path::PathBuf::from(s.settings().download_dir);
    fs::create_dir_all(&dir)?;
    let dest = dir.join(format!("LAN-Share-{}.lanidx", crate::util::now_ms()));
    let mut file = fs::File::create_new(&dest)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    Ok((dest.display().to_string(), code))
}
pub fn import(s: &AppState, path: &str, code: &str) -> Result<usize> {
    let mut data = Vec::new();
    fs::File::open(path)?.take((LIMIT + 1) as u64).read_to_end(&mut data)?;
    let rows = decode(&data, code)?;
    let db = s.db.lock().unwrap();
    for (_, name, m) in &rows {
        vault::register(&db, &crate::util::sanitize_file_name(name), m, false)?;
    }
    Ok(rows.len())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recovery_code_and_integrity() -> Result<()> {
        let code = new_code()?;
        let m = Manifest {
            key: hex::encode(random::<32>()?),
            size: 0,
            blocks: vec![],
        };
        let index = vec![(m.id(), "test.bin".into(), m)];
        let mut b = encode(&index, &code)?;
        assert_eq!(decode(&b, &code)?[0].0, index[0].0);
        assert!(decode(&b, &new_code()?).is_err());
        b[33] ^= 1;
        assert!(decode(&b, &code).is_err());
        Ok(())
    }
}
