use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParticipantRole { From, To, Cc, Bcc }

impl ParticipantRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::From => "from",
            Self::To => "to",
            Self::Cc => "cc",
            Self::Bcc => "bcc",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Participant {
    pub role: ParticipantRole,
    pub address: String,
    pub display_name: Option<String>,
}

#[derive(Clone, Debug)]
pub struct NewAttachment {
    pub filename: String,
    pub mime_type: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct NewMessage {
    pub message_id: String,
    pub in_reply_to: Option<String>,
    pub thread_key: String,
    pub sent_at_unix: i64,
    pub display_date: String,
    pub display_time: String,
    pub subject: String,
    pub preview: String,
    pub body_text: String,
    /// Sanitized HTML fragment, available to the future message renderer.
    pub body_html: Option<String>,
    pub unread: bool,
    pub headers_json: String,
    pub raw_mime: Vec<u8>,
    pub participants: Vec<Participant>,
    pub labels: Vec<(String, String)>,
    pub attachments: Vec<NewAttachment>,
}

#[derive(Clone, Debug)]
pub struct MessageRecord {
    pub id: i64,
    pub message_id: String,
    pub in_reply_to: Option<String>,
    pub thread_key: String,
    pub sent_at_unix: i64,
    pub subject: String,
    pub preview: String,
    pub body_text: String,
    /// Sanitized HTML fragment, available to the future message renderer.
    pub body_html: Option<String>,
    pub display_date: String,
    pub display_time: String,
    pub unread: bool,
    pub sender_name: String,
    pub sender_address: String,
    pub search_rank: Option<f64>,
    pub snippet: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct SearchQuery {
    pub terms: Vec<String>,
    pub from: Option<String>,
    pub after_unix: Option<i64>,
    pub before_unix: Option<i64>,
    pub thread_key: Option<String>,
}

#[derive(Clone, Debug)]
pub struct BlobRef {
    pub sha256: String,
    pub byte_len: u64,
    pub relative_path: String,
}

#[derive(Clone, Debug)]
pub struct IntegrityReport {
    pub sqlite: String,
    pub foreign_key_violations: usize,
    pub fts_consistent: bool,
}

#[derive(Clone, Debug, Default)]
pub struct GarbageCollectionReport {
    pub scanned: usize,
    pub removed: usize,
    pub bytes_reclaimed: u64,
    pub failures: Vec<String>,
}

pub fn compute_thread_key<'a>(
    message_id: &'a str,
    in_reply_to: Option<&'a str>,
    references: &'a [String],
) -> String {
    references.first().map(String::as_str)
        .or(in_reply_to)
        .unwrap_or(message_id)
        .trim()
        .to_string()
}

pub(crate) fn normalize_subject(subject: &str) -> String {
    let mut normalized = subject.trim().to_lowercase();
    loop {
        let trimmed = normalized.trim_start();
        let prefix = ["re:", "fw:", "fwd:"]
            .iter()
            .find(|prefix| trimmed.starts_with(*prefix));
        if let Some(prefix) = prefix {
            normalized = trimmed[prefix.len()..].trim_start().to_string();
        } else {
            return normalized;
        }
    }
}

pub(crate) fn default_data_dir() -> PathBuf {
    if cfg!(target_os = "windows") {
        if let Some(path) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(path).join("Missive");
        }
    } else if cfg!(target_os = "macos") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join("Library/Application Support/Missive");
        }
    } else if let Some(path) = std::env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(path).join("missive");
    } else if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".local/share/missive");
    }
    PathBuf::from(".missive")
}
