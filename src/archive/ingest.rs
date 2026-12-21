use crate::archive::model::{compute_thread_key, normalize_subject, NewMessage};
use crate::archive::{Archive, ArchiveError, Result};
use rusqlite::params;
use std::collections::BTreeMap;

impl Archive {
    pub fn ingest(&mut self, message: &NewMessage) -> Result<i64> {
        if message.message_id.trim().is_empty() {
            return Err(ArchiveError::Invalid("RFC Message-ID must not be empty".into()));
        }
        let metadata: serde_json::Value = serde_json::from_str(&message.headers_json)?;
        let metadata_text = serde_json::to_string(&metadata)?;
        let references = metadata.pointer("/headers/references")
            .and_then(serde_json::Value::as_str)
            .map(|value| value.split_whitespace().map(str::to_string).collect::<Vec<_>>())
            .unwrap_or_default();
        let parent_thread = if let Some(parent) = message.in_reply_to.as_deref() {
            self.connection.query_row(
                "SELECT thread_key FROM messages WHERE message_id = ?1", [parent], |row| row.get::<_, String>(0)
            ).ok()
        } else { None };
        let thread_key = if let Some(root) = references.first() {
            root.clone()
        } else if let Some(thread) = parent_thread {
            thread
        } else if let Some(parent) = message.in_reply_to.as_deref() {
            compute_thread_key(&message.message_id, Some(parent), &[])
        } else if !message.thread_key.trim().is_empty() {
            message.thread_key.trim().to_string()
        } else {
            message.message_id.clone()
        };

        let raw = self.blobs.put(&message.raw_mime)?;
        let mut attachment_refs = Vec::with_capacity(message.attachments.len());
        for attachment in &message.attachments {
            attachment_refs.push((attachment, self.blobs.put(&attachment.bytes)?));
        }
        let sender_text = message.participants.iter()
            .filter(|participant| participant.role.as_str() == "from")
            .map(|participant| match participant.display_name.as_deref() {
                Some(name) => format!("{name} <{}>", participant.address),
                None => participant.address.clone(),
            })
            .collect::<Vec<_>>().join(", ");
        let normalized_subject = normalize_subject(&message.subject);

        let transaction = self.connection.transaction()?;
        transaction.execute(
            "INSERT INTO messages (
                message_id, in_reply_to, thread_key, sent_at_unix, normalized_subject,
                body_text, body_html, sender_text, raw_sha256, raw_size_bytes, raw_mime_type, raw_relative_path,
                headers_jsonb, display_date, display_time, preview_text, is_unread
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, jsonb(?13), ?14, ?15, ?16, ?17)
             ON CONFLICT(message_id) DO UPDATE SET
                in_reply_to=excluded.in_reply_to, thread_key=excluded.thread_key,
                sent_at_unix=excluded.sent_at_unix, normalized_subject=excluded.normalized_subject,
                body_text=excluded.body_text, body_html=excluded.body_html, sender_text=excluded.sender_text,
                raw_sha256=excluded.raw_sha256, raw_size_bytes=excluded.raw_size_bytes,
                raw_mime_type=excluded.raw_mime_type, raw_relative_path=excluded.raw_relative_path,
                headers_jsonb=excluded.headers_jsonb,
                display_date=excluded.display_date, display_time=excluded.display_time,
                preview_text=excluded.preview_text, is_unread=excluded.is_unread",
            params![
                message.message_id, message.in_reply_to, thread_key,
                message.sent_at_unix, normalized_subject, message.body_text, message.body_html, sender_text,
                raw.sha256, raw.byte_len as i64, "message/rfc822", raw.relative_path, metadata_text,
                message.display_date, message.display_time, message.preview,
                if message.unread { 1_i64 } else { 0_i64 }
            ],
        )?;
        let id: i64 = transaction.query_row(
            "SELECT id FROM messages WHERE message_id = ?1", [&message.message_id], |row| row.get(0)
        )?;
        transaction.execute("DELETE FROM participants WHERE message_id = ?1", [id])?;
        transaction.execute("DELETE FROM labels WHERE message_id = ?1", [id])?;
        transaction.execute("DELETE FROM attachments WHERE message_id = ?1", [id])?;

        for participant in &message.participants {
            if participant.address.trim().is_empty() { continue; }
            transaction.execute(
                "INSERT INTO participants(message_id, role, address, normalized_address, display_name)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id, participant.role.as_str(), participant.address.trim(),
                    participant.address.trim().to_lowercase(), participant.display_name],
            )?;
        }
        for (kind, value) in &message.labels {
            if kind != "folder" && kind != "tag" {
                return Err(ArchiveError::Invalid(format!("unsupported label kind: {kind}")));
            }
            transaction.execute(
                "INSERT INTO labels(message_id, kind, value, normalized_value) VALUES (?1, ?2, ?3, ?4)",
                params![id, kind, value, value.to_lowercase()],
            )?;
        }
        for (attachment, blob) in attachment_refs {
            transaction.execute(
                "INSERT INTO attachments(message_id, sha256, filename, mime_type, byte_length, relative_path)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![id, blob.sha256, attachment.filename, attachment.mime_type,
                    blob.byte_len as i64, blob.relative_path],
            )?;
        }
        transaction.commit()?;
        Ok(id)
    }
}

#[derive(Clone, Debug)]
pub struct ParsedRfc822 {
    pub headers: BTreeMap<String, String>,
    pub body: String,
}

pub fn parse_rfc822(raw: &[u8]) -> Result<ParsedRfc822> {
    let text = String::from_utf8_lossy(raw);
    let (header_block, body) = if let Some((headers, body)) = text.split_once("\r\n\r\n") {
        (headers.to_string(), body.to_string())
    } else if let Some((headers, body)) = text.split_once("\n\n") {
        (headers.to_string(), body.to_string())
    } else {
        return Err(ArchiveError::Invalid("MIME message is missing the header/body separator".into()));
    };
    let mut headers = BTreeMap::new();
    let mut current_name: Option<String> = None;
    for line in header_block.lines() {
        if line.starts_with(' ') || line.starts_with('\t') {
            if let Some(name) = &current_name {
                let value = headers.entry(name.clone()).or_insert_with(String::new);
                value.push(' ');
                value.push_str(line.trim());
            }
            continue;
        }
        let (name, value) = line.split_once(':')
            .ok_or_else(|| ArchiveError::Invalid(format!("invalid MIME header line: {line}")))?;
        let normalized = name.trim().to_ascii_lowercase();
        if normalized.is_empty() { return Err(ArchiveError::Invalid("empty MIME header name".into())); }
        headers.entry(normalized.clone()).and_modify(|existing: &mut String| {
            existing.push_str(", ");
            existing.push_str(value.trim());
        }).or_insert_with(|| value.trim().to_string());
        current_name = Some(normalized);
    }
    Ok(ParsedRfc822 { headers, body: body.to_string() })
}
