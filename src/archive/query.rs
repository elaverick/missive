use crate::archive::model::{MessageRecord, SearchQuery};
use crate::archive::Result;
use rusqlite::{params_from_iter, types::Value, Connection, Row};

const MESSAGE_COLUMNS: &str = "
    m.id, m.message_id, m.in_reply_to, m.thread_key, m.sent_at_unix,
    m.normalized_subject, m.preview_text, m.body_text, m.body_html, m.display_date, m.display_time,
    m.is_unread,
    COALESCE((SELECT p.display_name FROM participants p WHERE p.message_id=m.id AND p.role='from' LIMIT 1), ''),
    COALESCE((SELECT p.address FROM participants p WHERE p.message_id=m.id AND p.role='from' LIMIT 1), '')
";

fn map_message(row: &Row<'_>, searched: bool) -> rusqlite::Result<MessageRecord> {
    Ok(MessageRecord {
        id: row.get(0)?,
        message_id: row.get(1)?,
        in_reply_to: row.get(2)?,
        thread_key: row.get(3)?,
        sent_at_unix: row.get(4)?,
        subject: row.get(5)?,
        preview: row.get(6)?,
        body_text: row.get(7)?,
        body_html: row.get(8)?,
        display_date: row.get(9)?,
        display_time: row.get(10)?,
        unread: row.get::<_, i64>(11)? != 0,
        sender_name: row.get(12)?,
        sender_address: row.get(13)?,
        search_rank: if searched { Some(row.get(14)?) } else { None },
        snippet: if searched { row.get(15)? } else { None },
    })
}

pub(crate) fn list_messages(connection: &Connection) -> Result<Vec<MessageRecord>> {
    let sql = format!("SELECT {MESSAGE_COLUMNS} FROM messages m ORDER BY m.sent_at_unix DESC, m.id DESC");
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map([], |row| map_message(row, false))?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub(crate) fn search(connection: &Connection, query: &SearchQuery) -> Result<Vec<MessageRecord>> {
    let use_fts = !query.terms.is_empty();
    let mut conditions = Vec::new();
    let mut values = Vec::new();
    if use_fts {
        conditions.push("messages_fts MATCH ?".to_string());
        let expression = query.terms.iter()
            .map(|term| format!("\"{}\"", term.replace('"', "\"\"")))
            .collect::<Vec<_>>().join(" AND ");
        values.push(Value::Text(expression));
    }
    if let Some(from) = &query.from {
        conditions.push("EXISTS (SELECT 1 FROM participants p WHERE p.message_id=m.id AND p.role='from' AND (p.normalized_address = lower(?) OR lower(COALESCE(p.display_name,'')) = lower(?)))".into());
        values.push(Value::Text(from.clone()));
        values.push(Value::Text(from.clone()));
    }
    if let Some(after) = query.after_unix {
        conditions.push("m.sent_at_unix >= ?".into());
        values.push(Value::Integer(after));
    }
    if let Some(before) = query.before_unix {
        conditions.push("m.sent_at_unix < ?".into());
        values.push(Value::Integer(before));
    }
    if let Some(thread) = &query.thread_key {
        conditions.push("m.thread_key = ?".into());
        values.push(Value::Text(thread.clone()));
    }
    let from_clause = if use_fts {
        "messages_fts JOIN messages m ON m.id=messages_fts.rowid"
    } else {
        "messages m"
    };
    let ranking = if use_fts { "bm25(messages_fts), snippet(messages_fts, 1, '', '', '…', 14)" } else { "0.0, ''" };
    let order = if use_fts { "bm25(messages_fts) ASC, m.sent_at_unix DESC" } else { "m.sent_at_unix DESC, m.id DESC" };
    let where_clause = if conditions.is_empty() { String::new() } else { format!("WHERE {}", conditions.join(" AND ")) };
    let sql = format!("SELECT {MESSAGE_COLUMNS}, {ranking} FROM {from_clause} {where_clause} ORDER BY {order}");
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(values.iter()), |row| map_message(row, true))?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

impl SearchQuery {
    pub fn parse(input: &str) -> Self {
        let mut result = Self::default();
        for token in lex(input) {
            if let Some(value) = token.strip_prefix("from:") {
                if !value.is_empty() { result.from = Some(value.to_string()); }
            } else if let Some(value) = token.strip_prefix("after:") {
                result.after_unix = parse_date(value);
            } else if let Some(value) = token.strip_prefix("before:") {
                result.before_unix = parse_date(value);
            } else if let Some(value) = token.strip_prefix("thread:") {
                if !value.is_empty() { result.thread_key = Some(value.to_string()); }
            } else if !token.trim().is_empty() {
                result.terms.push(token);
            }
        }
        result
    }
}

fn lex(input: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for character in input.chars() {
        match character {
            '"' => quoted = !quoted,
            value if value.is_whitespace() && !quoted => {
                if !current.is_empty() { result.push(std::mem::take(&mut current)); }
            }
            value => current.push(value),
        }
    }
    if !current.is_empty() { result.push(current); }
    result
}

fn parse_date(value: &str) -> Option<i64> {
    let mut parts = value.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next()?.parse().ok()?;
    let day: i64 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) { return None; }
    let adjusted_year = year - if month <= 2 { 1 } else { 0 };
    let era = adjusted_year.div_euclid(400);
    let year_of_era = adjusted_year - era * 400;
    let adjusted_month = month + if month > 2 { -3 } else { 9 };
    let day_of_year = (153 * adjusted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    Some((era * 146097 + day_of_era - 719468) * 86_400)
}
