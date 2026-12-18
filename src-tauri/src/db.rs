use anyhow::Result;
use rusqlite::{params, params_from_iter, types::Value, Connection, OptionalExtension};

use crate::models::{HistoryPage, HistoryRow, Profile, Settings, TransferView, TrustedPeer};
use crate::util::{default_nickname, hostname, now_ms, os_name, APP_VERSION};

pub fn init(conn: &Connection) -> Result<()> {
    conn.query_row("PRAGMA journal_mode=WAL", [], |_| Ok(()))?;
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS device_keys(id TEXT PRIMARY KEY, noise TEXT UNIQUE NOT NULL, signing TEXT UNIQUE NOT NULL);
        CREATE TABLE IF NOT EXISTS settings (
            key   TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS profile (
            id             INTEGER PRIMARY KEY CHECK (id = 1),
            device_id      TEXT NOT NULL,
            nickname       TEXT NOT NULL,
            device_name    TEXT NOT NULL,
            avatar         TEXT,
            status_message TEXT NOT NULL DEFAULT '',
            created_at     INTEGER NOT NULL,
            updated_at     INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS trusted_peers (
            device_id      TEXT PRIMARY KEY,
            nickname       TEXT NOT NULL,
            device_name    TEXT NOT NULL,
            os             TEXT NOT NULL,
            avatar         TEXT,
            status_message TEXT NOT NULL DEFAULT '',
            last_ip        TEXT NOT NULL,
            last_port      INTEGER NOT NULL,
            added_at       INTEGER NOT NULL,
            last_connected INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS history (
            id               TEXT PRIMARY KEY,
            direction        TEXT NOT NULL,
            peer_id          TEXT NOT NULL,
            peer_nickname    TEXT NOT NULL,
            peer_device_name TEXT NOT NULL,
            peer_ip          TEXT NOT NULL,
            file_name        TEXT NOT NULL,
            file_path        TEXT NOT NULL,
            size             INTEGER NOT NULL,
            transferred      INTEGER NOT NULL,
            status           TEXT NOT NULL,
            error            TEXT,
            created_at       INTEGER NOT NULL,
            finished_at      INTEGER NOT NULL,
            duration_ms      INTEGER NOT NULL,
            avg_speed        REAL NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_history_created ON history (created_at DESC);
        ",
    )?;
    crate::mailbox::init(conn)?;
    crate::chat_db::migrate(&conn)?;
    Ok(())
}

// ---------- profile ----------

pub fn load_or_create_profile(conn: &Connection) -> Result<Profile> {
    let existing = conn
        .query_row(
            "SELECT device_id, nickname, device_name, avatar, status_message FROM profile WHERE id = 1",
            [],
            |r| {
                Ok(Profile {
                    device_id: r.get(0)?,
                    nickname: r.get(1)?,
                    device_name: r.get(2)?,
                    avatar: r.get(3)?,
                    status_message: r.get(4)?,
                    os: os_name(),
                    app_version: APP_VERSION.into(),
                })
            },
        )
        .optional()?;
    if let Some(p) = existing {
        return Ok(p);
    }
    let profile = Profile {
        device_id: uuid::Uuid::new_v4().to_string(),
        nickname: default_nickname(),
        device_name: hostname(),
        os: os_name(),
        avatar: None,
        status_message: String::new(),
        app_version: APP_VERSION.into(),
    };
    let now = now_ms();
    conn.execute(
        "INSERT INTO profile (id, device_id, nickname, device_name, avatar, status_message, created_at, updated_at)
         VALUES (1, ?1, ?2, ?3, NULL, '', ?4, ?4)",
        params![profile.device_id, profile.nickname, profile.device_name, now],
    )?;
    Ok(profile)
}

pub fn save_profile(conn: &Connection, p: &Profile) -> Result<()> {
    conn.execute(
        "UPDATE profile SET nickname = ?1, device_name = ?2, avatar = ?3, status_message = ?4, updated_at = ?5 WHERE id = 1",
        params![p.nickname, p.device_name, p.avatar, p.status_message, now_ms()],
    )?;
    Ok(())
}

// ---------- settings (one row per key, JSON-encoded values) ----------

pub fn load_settings(conn: &Connection) -> Result<Settings> {
    let mut obj = match serde_json::to_value(Settings::default())? {
        serde_json::Value::Object(m) => m,
        _ => serde_json::Map::new(),
    };
    let mut stmt = conn.prepare("SELECT key, value FROM settings")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    for row in rows.flatten() {
        if let Ok(v) = serde_json::from_str(&row.1) {
            obj.insert(row.0, v);
        }
    }
    Ok(serde_json::from_value(serde_json::Value::Object(obj)).unwrap_or_default())
}

pub fn save_settings(conn: &Connection, s: &Settings) -> Result<()> {
    if let serde_json::Value::Object(map) = serde_json::to_value(s)? {
        let tx = conn.unchecked_transaction()?;
        for (k, v) in map {
            tx.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![k, v.to_string()],
            )?;
        }
        tx.commit()?;
    }
    Ok(())
}

// ---------- trusted peers ----------

pub fn upsert_trusted(conn: &Connection, p: &Profile, ip: &str, port: u16) -> Result<()> {
    let now = now_ms();
    conn.execute(
        "INSERT INTO trusted_peers (device_id, nickname, device_name, os, avatar, status_message, last_ip, last_port, added_at, last_connected)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)
         ON CONFLICT(device_id) DO UPDATE SET
            nickname = excluded.nickname, device_name = excluded.device_name, os = excluded.os,
            avatar = excluded.avatar, status_message = excluded.status_message,
            last_ip = excluded.last_ip, last_port = excluded.last_port, last_connected = excluded.last_connected",
        params![p.device_id, p.nickname, p.device_name, p.os, p.avatar, p.status_message, ip, port, now],
    )?;
    Ok(())
}

pub fn is_trusted(conn: &Connection, device_id: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM trusted_peers JOIN device_keys ON id=device_id WHERE device_id = ?1",
        params![device_id],
        |_| Ok(()),
    )
    .optional()
    .ok()
    .flatten()
    .is_some()
}

pub fn remove_trusted(conn: &Connection, device_id: &str) -> Result<()> {
    conn.execute("DELETE FROM mailbox WHERE recipient=?1", [device_id])?;
    conn.execute("DELETE FROM device_keys WHERE id = ?1", [device_id])?;
    conn.execute("DELETE FROM trusted_peers WHERE device_id = ?1", params![device_id])?;
    Ok(())
}

pub fn list_trusted(conn: &Connection) -> Result<Vec<TrustedPeer>> {
    let mut stmt = conn.prepare(
        "SELECT device_id, nickname, device_name, os, avatar, status_message, last_ip, last_port, last_connected FROM trusted_peers",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(TrustedPeer {
                profile: Profile {
                    device_id: r.get(0)?,
                    nickname: r.get(1)?,
                    device_name: r.get(2)?,
                    os: r.get(3)?,
                    avatar: r.get(4)?,
                    status_message: r.get(5)?,
                    app_version: String::new(),
                },
                last_ip: r.get(6)?,
                last_port: r.get::<_, i64>(7)? as u16,
                last_connected: r.get(8)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

// ---------- history ----------

pub fn insert_history(conn: &Connection, t: &TransferView) -> Result<()> {
    let duration = t.elapsed_ms;
    let avg = if duration > 0 {
        t.transferred as f64 * 1000.0 / duration as f64
    } else {
        0.0
    };
    conn.execute(
        "INSERT OR REPLACE INTO history (id, direction, peer_id, peer_nickname, peer_device_name, peer_ip, file_name, file_path,
            size, transferred, status, error, created_at, finished_at, duration_ms, avg_speed)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
        params![
            t.id,
            t.direction,
            t.peer_id,
            t.peer_nickname,
            t.peer_device_name,
            t.peer_ip,
            t.file_name,
            t.file_path,
            t.size as i64,
            t.transferred as i64,
            t.status,
            t.error,
            t.created_at,
            t.finished_at.unwrap_or_else(now_ms),
            duration as i64,
            avg
        ],
    )?;
    Ok(())
}

pub fn query_history(
    conn: &Connection,
    direction: Option<String>,
    status: Option<String>,
    search: Option<String>,
    limit: i64,
    offset: i64,
) -> Result<HistoryPage> {
    let mut clauses: Vec<&str> = Vec::new();
    let mut args: Vec<Value> = Vec::new();

    if let Some(d) = direction.filter(|d| !d.is_empty() && d != "all") {
        clauses.push("direction = ?");
        args.push(Value::Text(d));
    }
    if let Some(s) = status.filter(|s| !s.is_empty() && s != "all") {
        clauses.push("status = ?");
        args.push(Value::Text(s));
    }
    if let Some(q) = search.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        clauses.push("(file_name LIKE ? OR peer_nickname LIKE ? OR peer_device_name LIKE ? OR peer_ip LIKE ?)");
        let pattern = format!("%{q}%");
        for _ in 0..4 {
            args.push(Value::Text(pattern.clone()));
        }
    }
    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", clauses.join(" AND "))
    };

    let total: i64 = conn.query_row(
        &format!("SELECT COUNT(*) FROM history{where_sql}"),
        params_from_iter(args.iter()),
        |r| r.get(0),
    )?;

    let mut page_args = args.clone();
    page_args.push(Value::Integer(limit.clamp(1, 1000)));
    page_args.push(Value::Integer(offset.max(0)));

    let mut stmt = conn.prepare(&format!(
        "SELECT id, direction, peer_id, peer_nickname, peer_device_name, peer_ip, file_name, file_path,
                size, transferred, status, error, created_at, finished_at, duration_ms, avg_speed
         FROM history{where_sql} ORDER BY created_at DESC LIMIT ? OFFSET ?"
    ))?;
    let rows = stmt
        .query_map(params_from_iter(page_args.iter()), |r| {
            Ok(HistoryRow {
                id: r.get(0)?,
                direction: r.get(1)?,
                peer_id: r.get(2)?,
                peer_nickname: r.get(3)?,
                peer_device_name: r.get(4)?,
                peer_ip: r.get(5)?,
                file_name: r.get(6)?,
                file_path: r.get(7)?,
                size: r.get::<_, i64>(8)? as u64,
                transferred: r.get::<_, i64>(9)? as u64,
                status: r.get(10)?,
                error: r.get(11)?,
                created_at: r.get(12)?,
                finished_at: r.get(13)?,
                duration_ms: r.get::<_, i64>(14)? as u64,
                avg_speed: r.get(15)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let (sent, received): (i64, i64) = conn.query_row(
        "SELECT
            COALESCE(SUM(CASE WHEN direction = 'outgoing' AND status = 'completed' THEN size END), 0),
            COALESCE(SUM(CASE WHEN direction = 'incoming' AND status = 'completed' THEN size END), 0)
         FROM history",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;

    Ok(HistoryPage {
        rows,
        total,
        total_sent_bytes: sent,
        total_received_bytes: received,
    })
}

pub fn delete_history(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM history WHERE id = ?1", params![id])?;
    Ok(())
}

pub fn clear_history(conn: &Connection) -> Result<()> {
    conn.execute("DELETE FROM history", [])?;
    Ok(())
}
