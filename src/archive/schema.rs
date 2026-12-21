use rusqlite::Connection;
use crate::archive::{ArchiveError, Result};

pub(crate) const SCHEMA_VERSION: i64 = 5;

const SCHEMA_V1: &str = r#"
CREATE TABLE messages (
    id INTEGER PRIMARY KEY,
    message_id TEXT NOT NULL UNIQUE,
    in_reply_to TEXT,
    thread_key TEXT NOT NULL,
    sent_at_unix INTEGER NOT NULL,
    normalized_subject TEXT NOT NULL,
    body_text TEXT NOT NULL DEFAULT '',
    sender_text TEXT NOT NULL DEFAULT '',
    raw_sha256 TEXT NOT NULL,
    raw_size_bytes INTEGER NOT NULL,
    raw_mime_type TEXT NOT NULL DEFAULT 'message/rfc822',
    raw_relative_path TEXT NOT NULL,
    headers_jsonb BLOB NOT NULL,
    display_date TEXT NOT NULL DEFAULT '',
    display_time TEXT NOT NULL DEFAULT '',
    preview_text TEXT NOT NULL DEFAULT '',
    is_unread INTEGER NOT NULL DEFAULT 0 CHECK (is_unread IN (0, 1))
);

CREATE INDEX messages_thread_sent_idx ON messages(thread_key, sent_at_unix);
CREATE INDEX messages_in_reply_to_idx ON messages(in_reply_to);
CREATE INDEX messages_sent_at_idx ON messages(sent_at_unix DESC);

CREATE TABLE participants (
    id INTEGER PRIMARY KEY,
    message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    role TEXT NOT NULL CHECK (role IN ('from', 'to', 'cc', 'bcc')),
    address TEXT NOT NULL,
    normalized_address TEXT NOT NULL,
    display_name TEXT
);
CREATE INDEX participants_address_idx ON participants(normalized_address, role);
CREATE INDEX participants_message_role_idx ON participants(message_id, role);

CREATE TABLE labels (
    id INTEGER PRIMARY KEY,
    message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('folder', 'tag')),
    value TEXT NOT NULL,
    normalized_value TEXT NOT NULL
);
CREATE INDEX labels_lookup_idx ON labels(kind, normalized_value);
CREATE INDEX labels_message_idx ON labels(message_id, kind);

CREATE TABLE attachments (
    id INTEGER PRIMARY KEY,
    message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    sha256 TEXT NOT NULL,
    filename TEXT NOT NULL,
    mime_type TEXT NOT NULL,
    byte_length INTEGER NOT NULL CHECK (byte_length >= 0),
    relative_path TEXT NOT NULL
);
CREATE INDEX attachments_sha256_idx ON attachments(sha256);

CREATE VIRTUAL TABLE messages_fts USING fts5(
    normalized_subject, body_text, sender_text,
    content='messages', content_rowid='id',
    tokenize='unicode61 remove_diacritics 2'
);

CREATE TRIGGER messages_ai AFTER INSERT ON messages BEGIN
    INSERT INTO messages_fts(rowid, normalized_subject, body_text, sender_text)
    VALUES (new.id, new.normalized_subject, new.body_text, new.sender_text);
END;
CREATE TRIGGER messages_ad AFTER DELETE ON messages BEGIN
    INSERT INTO messages_fts(messages_fts, rowid, normalized_subject, body_text, sender_text)
    VALUES ('delete', old.id, old.normalized_subject, old.body_text, old.sender_text);
END;
CREATE TRIGGER messages_au AFTER UPDATE ON messages BEGIN
    INSERT INTO messages_fts(messages_fts, rowid, normalized_subject, body_text, sender_text)
    VALUES ('delete', old.id, old.normalized_subject, old.body_text, old.sender_text);
    INSERT INTO messages_fts(rowid, normalized_subject, body_text, sender_text)
    VALUES (new.id, new.normalized_subject, new.body_text, new.sender_text);
END;
"#;

pub(crate) fn migrate(connection: &mut Connection) -> Result<()> {
    connection.pragma_update(None, "foreign_keys", true)?;
    let _: String = connection.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
    connection.pragma_update(None, "synchronous", 2_i64)?;
    connection.busy_timeout(std::time::Duration::from_secs(5))?;
    let mut version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version > SCHEMA_VERSION {
        return Err(ArchiveError::Invalid(format!("archive schema version {version} is newer than this application supports")));
    }
    if version < 1 {
        let transaction = connection.transaction()?;
        transaction.execute_batch(SCHEMA_V1)?;
        transaction.pragma_update(None, "user_version", 1_i64)?;
        transaction.commit()?;
        version = 1;
    }
    if version < 3 {
        let transaction = connection.transaction()?;
        transaction.execute_batch("ALTER TABLE messages ADD COLUMN body_html TEXT;")?;
        transaction.pragma_update(None, "user_version", 3_i64)?;
        transaction.commit()?;
        version = 3;
    }
    if version < 4 {
        let transaction = connection.transaction()?;
        transaction.pragma_update(None, "user_version", 4_i64)?;
        transaction.commit()?;
    }
    Ok(())
}
