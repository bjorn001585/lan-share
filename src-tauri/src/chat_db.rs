//! SQLite storage for the replicated chat log, group metadata, receipts and notifications.

use std::collections::HashMap;

use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension, Row};

use crate::models::{NotificationView, WireChatMeta, WireMember, WireMessage, WireReceipt};

pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS chats (
            id            TEXT PRIMARY KEY,
            kind          TEXT NOT NULL,
            name          TEXT NOT NULL DEFAULT '',
            avatar        TEXT,
            created_by    TEXT NOT NULL,
            created_at    INTEGER NOT NULL,
            version       INTEGER NOT NULL DEFAULT 0,
            updated_by    TEXT NOT NULL DEFAULT '',
            updated_at    INTEGER NOT NULL,
            last_read_at  INTEGER NOT NULL DEFAULT 0,
            muted         INTEGER NOT NULL DEFAULT 0,
            left_group    INTEGER NOT NULL DEFAULT 0,
            last_activity INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS chat_members (
            chat_id     TEXT NOT NULL,
            device_id   TEXT NOT NULL,
            nickname    TEXT NOT NULL,
            device_name TEXT NOT NULL,
            os          TEXT NOT NULL DEFAULT '',
            avatar      TEXT,
            role        TEXT NOT NULL,
            added_by    TEXT NOT NULL DEFAULT '',
            added_at    INTEGER NOT NULL,
            PRIMARY KEY (chat_id, device_id)
        );
        CREATE INDEX IF NOT EXISTS idx_members_device ON chat_members (device_id);
        CREATE TABLE IF NOT EXISTS chat_messages (
            id                 TEXT PRIMARY KEY,
            chat_id            TEXT NOT NULL,
            author_id          TEXT NOT NULL,
            author_nickname    TEXT NOT NULL,
            author_device_name TEXT NOT NULL DEFAULT '',
            seq                INTEGER NOT NULL,
            lamport            INTEGER NOT NULL,
            kind               TEXT NOT NULL,
            body               TEXT NOT NULL DEFAULT '',
            image              TEXT,
            file_name          TEXT,
            file_size          INTEGER,
            created_at         INTEGER NOT NULL,
            received_at        INTEGER NOT NULL,
            local_path         TEXT,
            file_state         TEXT NOT NULL DEFAULT 'none',
            UNIQUE (chat_id, author_id, seq)
        );
        CREATE INDEX IF NOT EXISTS idx_messages_chat ON chat_messages (chat_id, lamport, created_at);
        CREATE TABLE IF NOT EXISTS chat_receipts (
            msg_id    TEXT NOT NULL,
            chat_id   TEXT NOT NULL,
            device_id TEXT NOT NULL,
            status    TEXT NOT NULL,
            ts        INTEGER NOT NULL,
            PRIMARY KEY (msg_id, device_id)
        );
        CREATE INDEX IF NOT EXISTS idx_receipts_chat ON chat_receipts (chat_id);
        CREATE TABLE IF NOT EXISTS notifications (
            id         TEXT PRIMARY KEY,
            category   TEXT NOT NULL,
            kind       TEXT NOT NULL,
            title      TEXT NOT NULL,
            body       TEXT NOT NULL,
            ref_id     TEXT,
            avatar     TEXT,
            created_at INTEGER NOT NULL,
            read       INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_notifications_created ON notifications (created_at DESC);
        ",
    )?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS group_removals(chat TEXT,peer TEXT,record TEXT,PRIMARY KEY(chat,peer));
        CREATE TABLE IF NOT EXISTS group_proofs(chat TEXT PRIMARY KEY,keys_json TEXT,sig TEXT);
        CREATE TABLE IF NOT EXISTS own_sequences(chat TEXT,author TEXT,seq INTEGER,PRIMARY KEY(chat,author));",
    )?;
    for (table, col) in [
        ("chat_messages", "signature"),
        ("chat_messages", "manifest"),
        ("chat_receipts", "signature"),
    ] {
        let present: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name=?2)",
            [table, col],
            |r| r.get(0),
        )?;
        if !present {
            conn.execute_batch(&format!(
                "ALTER TABLE {table} ADD COLUMN {col} TEXT NOT NULL DEFAULT ''"
            ))?;
        }
    }
    Ok(())
}

pub struct StoredMessage {
    pub wire: WireMessage,
    pub local_path: Option<String>,
    pub file_state: String,
}

pub struct ChatRow {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub avatar: Option<String>,
    pub created_by: String,
    pub created_at: i64,
    pub last_read_at: i64,
    pub muted: bool,
    pub left: bool,
    pub last_activity: i64,
}

// ---------- chats & members ----------

const CHAT_COLS: &str =
    "id, kind, name, avatar, created_by, created_at, last_read_at, muted, left_group, last_activity";

fn chat_from_row(r: &Row) -> rusqlite::Result<ChatRow> {
    Ok(ChatRow {
        id: r.get(0)?,
        kind: r.get(1)?,
        name: r.get(2)?,
        avatar: r.get(3)?,
        created_by: r.get(4)?,
        created_at: r.get(5)?,
        last_read_at: r.get(6)?,
        muted: r.get::<_, i64>(7)? != 0,
        left: r.get::<_, i64>(8)? != 0,
        last_activity: r.get(9)?,
    })
}

pub fn chat_row(conn: &Connection, id: &str) -> Result<Option<ChatRow>> {
    Ok(conn
        .query_row(
            &format!("SELECT {CHAT_COLS} FROM chats WHERE id = ?1"),
            params![id],
            chat_from_row,
        )
        .optional()?)
}

pub fn list_chat_rows(conn: &Connection) -> Result<Vec<ChatRow>> {
    let mut stmt = conn.prepare(&format!("SELECT {CHAT_COLS} FROM chats ORDER BY last_activity DESC"))?;
    let rows = stmt.query_map([], chat_from_row)?.collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn members(conn: &Connection, chat_id: &str) -> Result<Vec<WireMember>> {
    let mut stmt = conn.prepare(
        "SELECT device_id, nickname, device_name, os, avatar, role, added_by, added_at FROM chat_members
         WHERE chat_id = ?1
         ORDER BY CASE role WHEN 'owner' THEN 0 WHEN 'admin' THEN 1 ELSE 2 END, added_at",
    )?;
    let rows = stmt
        .query_map(params![chat_id], |r| {
            Ok(WireMember {
                device_id: r.get(0)?,
                nickname: r.get(1)?,
                device_name: r.get(2)?,
                os: r.get(3)?,
                avatar: r.get(4)?,
                role: r.get(5)?,
                added_by: r.get(6)?,
                added_at: r.get(7)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn get_meta(conn: &Connection, id: &str) -> Result<Option<WireChatMeta>> {
    let row = conn
        .query_row(
            "SELECT id, kind, name, avatar, created_by, created_at, version, updated_by, updated_at
             FROM chats WHERE id = ?1 AND kind = 'group'",
            params![id],
            |r| {
                Ok(WireChatMeta {
                    id: r.get(0)?,
                    kind: r.get(1)?,
                    name: r.get(2)?,
                    avatar: r.get(3)?,
                    created_by: r.get(4)?,
                    created_at: r.get(5)?,
                    version: r.get(6)?,
                    updated_by: r.get(7)?,
                    updated_at: r.get(8)?,
                    members: Vec::new(),
                    keys: Default::default(),
                    signature: String::new(),
                })
            },
        )
        .optional()?;
    let Some(mut meta) = row else {
        return Ok(None);
    };
    meta.members = members(conn, id)?;
    if let Some((keys, sig)) = conn
        .query_row("SELECT keys_json,sig FROM group_proofs WHERE chat=?1", [id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .optional()?
    {
        meta.keys = serde_json::from_str(&keys)?;
        meta.signature = sig;
    }
    Ok(Some(meta))
}

pub fn save_meta(conn: &Connection, meta: &WireChatMeta, me: &str) -> Result<()> {
    let left = !meta.members.iter().any(|m| m.device_id == me);
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO chats (id, kind, name, avatar, created_by, created_at, version, updated_by, updated_at, left_group, last_activity)
         VALUES (?1, 'group', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?8)
         ON CONFLICT(id) DO UPDATE SET
            name = excluded.name, avatar = excluded.avatar, version = excluded.version,
            updated_by = excluded.updated_by, updated_at = excluded.updated_at,
            left_group = excluded.left_group,
            last_activity = MAX(chats.last_activity, excluded.last_activity)",
        params![
            meta.id,
            meta.name,
            meta.avatar,
            meta.created_by,
            meta.created_at,
            meta.version,
            meta.updated_by,
            meta.updated_at,
            left as i64
        ],
    )?;
    tx.execute(
        "INSERT OR REPLACE INTO group_proofs VALUES(?1,?2,?3)",
        params![meta.id, serde_json::to_string(&meta.keys)?, meta.signature],
    )?;
    let previous = members(&tx, &meta.id)?;
    for m in previous {
        if !meta.members.iter().any(|entry| entry.device_id == m.device_id) {
            tx.execute(
                "INSERT OR REPLACE INTO group_removals VALUES(?1,?2,?3)",
                params![meta.id, m.device_id, serde_json::to_string(meta)?],
            )?;
        }
    }
    tx.execute("DELETE FROM chat_members WHERE chat_id = ?1", params![meta.id])?;
    for m in &meta.members {
        tx.execute(
            "DELETE FROM group_removals WHERE chat=?1 AND peer=?2",
            params![meta.id, m.device_id],
        )?;
        tx.execute(
            "INSERT INTO chat_members (chat_id, device_id, nickname, device_name, os, avatar, role, added_by, added_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                meta.id,
                m.device_id,
                m.nickname,
                m.device_name,
                m.os,
                m.avatar,
                m.role,
                m.added_by,
                m.added_at
            ],
        )?;
    }
    tx.commit()?;
    Ok(())
}

pub fn ensure_direct(conn: &Connection, id: &str, created_by: &str, now: i64) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO chats (id, kind, name, avatar, created_by, created_at, version, updated_by, updated_at, last_activity)
         VALUES (?1, 'direct', '', NULL, ?2, ?3, 0, '', ?3, ?3)",
        params![id, created_by, now],
    )?;
    Ok(())
}

pub fn groups_with_member(conn: &Connection, device_id: &str) -> Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT chat_id FROM chat_members WHERE device_id = ?1")?;
    let rows = stmt
        .query_map(params![device_id], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn mark_read(conn: &Connection, chat_id: &str, ts: i64) -> Result<()> {
    conn.execute(
        "UPDATE chats SET last_read_at = MAX(last_read_at, ?2) WHERE id = ?1",
        params![chat_id, ts],
    )?;
    Ok(())
}

pub fn set_muted(conn: &Connection, chat_id: &str, muted: bool) -> Result<()> {
    conn.execute(
        "UPDATE chats SET muted = ?2 WHERE id = ?1",
        params![chat_id, muted as i64],
    )?;
    Ok(())
}

pub fn delete_chat(conn: &Connection, chat_id: &str) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM group_removals WHERE chat=?1", [chat_id])?;
    tx.execute("DELETE FROM group_proofs WHERE chat=?1", [chat_id])?;
    tx.execute(
        "DELETE FROM mailbox WHERE msg IN (SELECT id FROM chat_messages WHERE chat_id=?1)",
        [chat_id],
    )?;
    tx.execute("DELETE FROM chat_messages WHERE chat_id = ?1", params![chat_id])?;
    tx.execute("DELETE FROM chat_receipts WHERE chat_id = ?1", params![chat_id])?;
    tx.execute("DELETE FROM chat_members WHERE chat_id = ?1", params![chat_id])?;
    tx.execute("DELETE FROM chats WHERE id = ?1", params![chat_id])?;
    tx.commit()?;
    Ok(())
}

pub fn unread_count(conn: &Connection, chat_id: &str, last_read: i64, me: &str) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM chat_messages
         WHERE chat_id = ?1 AND received_at > ?2 AND author_id != ?3 AND kind != 'system'",
        params![chat_id, last_read, me],
        |r| r.get(0),
    )?)
}

// ---------- messages ----------

const MSG_COLS: &str = "id, chat_id, author_id, author_nickname, author_device_name, seq, lamport, kind, body, image, file_name, file_size, created_at, signature, manifest";

fn wire_from_row(r: &Row) -> rusqlite::Result<WireMessage> {
    Ok(WireMessage {
        id: r.get(0)?,
        chat_id: r.get(1)?,
        author_id: r.get(2)?,
        author_nickname: r.get(3)?,
        author_device_name: r.get(4)?,
        seq: r.get(5)?,
        lamport: r.get(6)?,
        kind: r.get(7)?,
        body: r.get(8)?,
        image: r.get(9)?,
        file_name: r.get(10)?,
        file_size: r.get::<_, Option<i64>>(11)?.map(|v| v as u64),
        created_at: r.get(12)?,
        signature: r.get(13)?,
        manifest: serde_json::from_str(&r.get::<_, String>(14)?).ok(),
    })
}

fn stored_from_row(r: &Row) -> rusqlite::Result<StoredMessage> {
    Ok(StoredMessage {
        wire: wire_from_row(r)?,
        local_path: r.get(15)?,
        file_state: r.get(16)?,
    })
}

/// Returns true when the message was new. Duplicates (same id or same author+seq) are ignored.
pub fn insert_message(
    conn: &Connection,
    m: &WireMessage,
    received_at: i64,
    local_path: Option<&str>,
    file_state: &str,
) -> Result<bool> {
    let n = conn.execute(
        &format!(
            "INSERT OR IGNORE INTO chat_messages ({MSG_COLS}, received_at, local_path, file_state)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)"
        ),
        params![
            m.id,
            m.chat_id,
            m.author_id,
            m.author_nickname,
            m.author_device_name,
            m.seq,
            m.lamport,
            m.kind,
            m.body,
            m.image,
            m.file_name,
            m.file_size.map(|v| v as i64),
            m.created_at,
            m.signature,
            serde_json::to_string(&m.manifest)?,
            received_at,
            local_path,
            file_state
        ],
    )?;
    if n > 0 {
        conn.execute("INSERT INTO own_sequences VALUES(?1,?2,?3) ON CONFLICT(chat,author) DO UPDATE SET seq=MAX(seq,excluded.seq)",params![m.chat_id,m.author_id,m.seq])?;
        conn.execute(
            "UPDATE chats SET last_activity = MAX(last_activity, ?2) WHERE id = ?1",
            params![
                m.chat_id,
                m.created_at.max(received_at.min(m.created_at.saturating_add(60_000)))
            ],
        )?;
    }
    Ok(n > 0)
}

pub fn next_seq(conn: &Connection, chat_id: &str, author: &str) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT MAX(COALESCE(MAX(seq),0),COALESCE((SELECT seq FROM own_sequences WHERE chat=?1 AND author=?2),0))+1 FROM chat_messages WHERE chat_id = ?1 AND author_id = ?2",
        params![chat_id, author],
        |r| r.get(0),
    )?)
}

pub fn max_lamport(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("SELECT COALESCE(MAX(lamport), 0) FROM chat_messages", [], |r| r.get(0))?)
}

/// Highest contiguous seq held per author. Gaps (from out-of-order relays) stop the head,
/// so the next sync re-requests everything after the gap and fills it.
pub fn heads(conn: &Connection, chat_id: &str) -> Result<HashMap<String, i64>> {
    let mut stmt =
        conn.prepare("SELECT author_id, seq FROM chat_messages WHERE chat_id = ?1 ORDER BY author_id, seq")?;
    let rows = stmt.query_map(params![chat_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
    let mut out: HashMap<String, i64> = HashMap::new();
    let mut blocked: HashMap<String, bool> = HashMap::new();
    for row in rows.flatten() {
        let (author, seq) = row;
        if *blocked.get(&author).unwrap_or(&false) {
            continue;
        }
        let head = out.entry(author.clone()).or_insert(0);
        if seq == *head + 1 {
            *head = seq;
        } else if seq > *head + 1 {
            blocked.insert(author, true);
        }
    }
    Ok(out)
}

pub fn messages_after(
    conn: &Connection,
    chat_id: &str,
    heads: &HashMap<String, i64>,
) -> Result<(Vec<WireMessage>, bool)> {
    let authors = conn
        .prepare("SELECT DISTINCT author_id FROM chat_messages WHERE chat_id=?1")?
        .query_map([chat_id], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut query = conn.prepare(&format!("SELECT {MSG_COLS} FROM chat_messages WHERE chat_id=?1 AND author_id=?2 AND seq>?3 AND signature!='' ORDER BY seq LIMIT 256"))?;
    let mut rows = Vec::new();
    let mut bytes = 0;
    for author in authors {
        let cursor = heads.get(&author).copied().unwrap_or(0);
        for row in query.query_map(params![chat_id, author, cursor], wire_from_row)? {
            let msg = row?;
            bytes += serde_json::to_vec(&msg)?.len();
            rows.push(msg);
            if bytes >= 12 * 1024 * 1024 || rows.len() >= 256 {
                return Ok((rows, true));
            }
        }
    }
    Ok((rows, false))
}

pub fn list_messages(conn: &Connection, chat_id: &str, before: Option<i64>, limit: i64) -> Result<Vec<StoredMessage>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {MSG_COLS}, local_path, file_state FROM chat_messages
         WHERE chat_id = ?1 AND (?2 IS NULL OR lamport < ?2)
         ORDER BY lamport DESC, created_at DESC LIMIT ?3"
    ))?;
    let mut rows = stmt
        .query_map(params![chat_id, before, limit.clamp(1, 500)], stored_from_row)?
        .collect::<Result<Vec<_>, _>>()?;
    rows.reverse();
    Ok(rows)
}

pub fn last_message(conn: &Connection, chat_id: &str) -> Result<Option<WireMessage>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {MSG_COLS} FROM chat_messages WHERE chat_id = ?1 ORDER BY lamport DESC, created_at DESC LIMIT 1"
            ),
            params![chat_id],
            wire_from_row,
        )
        .optional()?)
}

pub fn get_message(conn: &Connection, id: &str) -> Result<Option<StoredMessage>> {
    Ok(conn
        .query_row(
            &format!("SELECT {MSG_COLS}, local_path, file_state FROM chat_messages WHERE id = ?1"),
            params![id],
            stored_from_row,
        )
        .optional()?)
}

pub fn set_file_state(conn: &Connection, msg_id: &str, state: &str, local_path: Option<&str>) -> Result<()> {
    match local_path {
        Some(p) => conn.execute(
            "UPDATE chat_messages SET file_state = ?2, local_path = ?3 WHERE id = ?1",
            params![msg_id, state, p],
        )?,
        None => conn.execute(
            "UPDATE chat_messages SET file_state = ?2 WHERE id = ?1",
            params![msg_id, state],
        )?,
    };
    Ok(())
}

// ---------- receipts ----------

pub fn upsert_receipt(conn: &Connection, r: &WireReceipt) -> Result<bool> {
    let existing: Option<i64> = conn
        .query_row(
            "SELECT ts FROM chat_receipts WHERE msg_id = ?1 AND device_id = ?2",
            params![r.msg_id, r.device_id],
            |row| row.get(0),
        )
        .optional()?;
    if matches!(existing, Some(ts) if ts >= r.ts) {
        return Ok(false);
    }
    conn.execute(
        "INSERT OR REPLACE INTO chat_receipts (msg_id, chat_id, device_id, status, ts, signature) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![r.msg_id, r.chat_id, r.device_id, r.status, r.ts,r.signature],
    )?;
    Ok(true)
}

pub fn receipts_for_chat(conn: &Connection, chat_id: &str) -> Result<Vec<WireReceipt>> {
    let mut stmt =
        conn.prepare("SELECT msg_id, chat_id, device_id, status, ts, signature FROM chat_receipts WHERE chat_id = ?1")?;
    let rows = stmt
        .query_map(params![chat_id], |r| {
            Ok(WireReceipt {
                msg_id: r.get(0)?,
                chat_id: r.get(1)?,
                device_id: r.get(2)?,
                status: r.get(3)?,
                ts: r.get(4)?,
                signature: r.get(5)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

// ---------- notifications ----------

pub fn insert_notification(conn: &Connection, n: &NotificationView) -> Result<()> {
    conn.execute(
        "INSERT INTO notifications (id, category, kind, title, body, ref_id, avatar, created_at, read)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0)",
        params![
            n.id,
            n.category,
            n.kind,
            n.title,
            n.body,
            n.ref_id,
            n.avatar,
            n.created_at
        ],
    )?;
    conn.execute(
        "DELETE FROM notifications WHERE id NOT IN (SELECT id FROM notifications ORDER BY created_at DESC LIMIT 500)",
        [],
    )?;
    Ok(())
}

pub fn list_notifications(conn: &Connection, limit: i64) -> Result<Vec<NotificationView>> {
    let mut stmt = conn.prepare(
        "SELECT id, category, kind, title, body, ref_id, avatar, created_at, read
         FROM notifications ORDER BY created_at DESC LIMIT ?1",
    )?;
    let rows = stmt
        .query_map(params![limit.clamp(1, 500)], |r| {
            Ok(NotificationView {
                id: r.get(0)?,
                category: r.get(1)?,
                kind: r.get(2)?,
                title: r.get(3)?,
                body: r.get(4)?,
                ref_id: r.get(5)?,
                avatar: r.get(6)?,
                created_at: r.get(7)?,
                read: r.get::<_, i64>(8)? != 0,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn unread_notifications(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("SELECT COUNT(*) FROM notifications WHERE read = 0", [], |r| r.get(0))?)
}

pub fn mark_notifications_read(conn: &Connection, ids: Option<Vec<String>>) -> Result<()> {
    match ids {
        None => {
            conn.execute("UPDATE notifications SET read = 1 WHERE read = 0", [])?;
        }
        Some(list) => {
            for id in list {
                conn.execute("UPDATE notifications SET read = 1 WHERE id = ?1", params![id])?;
            }
        }
    }
    Ok(())
}

pub fn clear_notifications(conn: &Connection) -> Result<()> {
    conn.execute("DELETE FROM notifications", [])?;
    Ok(())
}

pub fn removals_for(db: &Connection, peer: &str) -> Result<Vec<WireChatMeta>> {
    let mut stmt = db.prepare("SELECT record FROM group_removals WHERE peer=?1")?;
    let records = stmt.query_map([peer], |r| r.get::<_, String>(0))?;
    records.map(|r| Ok(serde_json::from_str(&r?)?)).collect()
}
