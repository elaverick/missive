mod cas;
mod index;
mod ingest;
mod maintenance;
mod model;
mod mime;
pub mod html;
mod query;
pub(crate) mod samples;
mod schema;

#[cfg(test)]
mod tests;

pub use cas::ContentStore;
pub use ingest::{parse_rfc822, ParsedRfc822};
pub use model::{
    compute_thread_key, GarbageCollectionReport, IntegrityReport, MessageRecord, NewAttachment,
    NewMessage, Participant, ParticipantRole, SearchQuery,
};

use rusqlite::Connection;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub enum ArchiveError {
    Sqlite(rusqlite::Error),
    Io(std::io::Error),
    Json(serde_json::Error),
    Invalid(String),
}
pub type Result<T> = std::result::Result<T, ArchiveError>;

impl std::fmt::Display for ArchiveError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Sqlite(error) => write!(formatter, "SQLite archive error: {error}"),
            Self::Io(error) => write!(formatter, "archive filesystem error: {error}"),
            Self::Json(error) => write!(formatter, "message metadata error: {error}"),
            Self::Invalid(message) => formatter.write_str(message),
        }
    }
}
impl std::error::Error for ArchiveError {}
impl From<rusqlite::Error> for ArchiveError { fn from(value: rusqlite::Error) -> Self { Self::Sqlite(value) } }
impl From<std::io::Error> for ArchiveError { fn from(value: std::io::Error) -> Self { Self::Io(value) } }
impl From<serde_json::Error> for ArchiveError { fn from(value: serde_json::Error) -> Self { Self::Json(value) } }

pub struct Archive {
    pub(crate) connection: Connection,
    pub(crate) blobs: ContentStore,
}

impl Archive {
    pub fn open_default() -> Result<Self> {
        let root = model::default_data_dir();
        Self::open(root.join("archive.sqlite3"), root.join("blobs"))
    }

    pub fn open(database_path: impl AsRef<Path>, blob_root: impl Into<PathBuf>) -> Result<Self> {
        if let Some(parent) = database_path.as_ref().parent().filter(|path| !path.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        Self::from_connection(Connection::open(database_path)?, blob_root)
    }

    pub fn open_in_memory(blob_root: impl Into<PathBuf>) -> Result<Self> {
        Self::from_connection(Connection::open_in_memory()?, blob_root)
    }

    fn from_connection(mut connection: Connection, blob_root: impl Into<PathBuf>) -> Result<Self> {
        let previous_version: i64 =
            connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        schema::migrate(&mut connection)?;
        let mut archive = Self {
            connection,
            blobs: ContentStore::new(blob_root),
        };

        // Version 2 also refreshes parsed message text. This is deliberately a
        // one-time migration so previously imported HTML-heavy messages receive
        // the improved preview extraction without reprocessing the archive on
        // every launch.
        if previous_version < schema::SCHEMA_VERSION {
            archive.reparse_stored_mime_messages()?;
            archive.connection.pragma_update(
                None,
                "user_version",
                schema::SCHEMA_VERSION,
            )?;
        }

        Ok(archive)
    }

    fn reparse_stored_mime_messages(&mut self) -> Result<usize> {
        let records = {
            let mut statement = self.connection.prepare(
                "SELECT id, raw_sha256, is_unread FROM messages WHERE raw_size_bytes > 0 ORDER BY id"
            )?;
            let rows = statement.query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)? != 0,
                ))
            })?;
            let records = rows.collect::<rusqlite::Result<Vec<_>>>()?;
            records
        };

        let mut refreshed = 0usize;
        for (id, sha256, unread) in records {
            let labels = {
                let mut statement = self.connection.prepare(
                    "SELECT kind, value FROM labels WHERE message_id = ?1 ORDER BY id"
                )?;
                let rows = statement.query_map([id], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?;
                let labels = rows.collect::<rusqlite::Result<Vec<_>>>()?;
                labels
            };

            let Ok(raw_mime) = self.blobs.read(&sha256) else {
                continue;
            };
            let Ok(message) = mime::parse_message(&raw_mime, unread, labels) else {
                continue;
            };
            self.ingest(&message)?;
            refreshed += 1;
        }

        Ok(refreshed)
    }

    pub fn seed_if_empty(&mut self) -> Result<usize> {
        if self.message_count()? != 0 { return Ok(0); }
        let messages = samples::sample_messages();
        for message in &messages { self.ingest(message)?; }
        Ok(messages.len())
    }

    pub fn message_count(&self) -> Result<usize> {
        Ok(self.connection.query_row("SELECT count(*) FROM messages", [], |row| row.get::<_, i64>(0))? as usize)
    }

    pub fn list_messages(&self) -> Result<Vec<MessageRecord>> { query::list_messages(&self.connection) }
    pub fn search(&self, query: &SearchQuery) -> Result<Vec<MessageRecord>> { query::search(&self.connection, query) }

    pub fn mark_read(&mut self, message_id: &str) -> Result<()> {
        self.connection.execute("UPDATE messages SET is_unread = 0 WHERE message_id = ?1", [message_id])?;
        Ok(())
    }

    pub fn mark_unread(&mut self, message_id: &str) -> Result<()> {
        self.connection.execute("UPDATE messages SET is_unread = 1 WHERE message_id = ?1", [message_id])?;
        Ok(())
    }

    pub fn read_raw_message(&self, message_id: &str) -> Result<Vec<u8>> {
        let sha: String = self.connection.query_row(
            "SELECT raw_sha256 FROM messages WHERE message_id = ?1", [message_id], |row| row.get(0)
        )?;
        self.blobs.read(&sha)
    }

    pub fn read_blob(&self, sha256: &str) -> Result<Vec<u8>> { self.blobs.read(sha256) }
    pub fn rebuild_fts(&mut self) -> Result<()> { index::rebuild(&self.connection) }
    pub fn optimize_fts(&self) -> Result<()> { index::optimize(&self.connection) }
    pub fn integrity_check(&mut self) -> Result<IntegrityReport> { maintenance::integrity_check(&mut self.connection) }
    pub fn vacuum(&mut self) -> Result<()> { maintenance::vacuum(&self.connection) }
    pub fn collect_orphan_blobs(&self) -> Result<GarbageCollectionReport> {
        maintenance::collect_orphan_blobs(&self.connection, &self.blobs)
    }
}
