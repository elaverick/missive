use crate::archive::model::{NewAttachment, NewMessage, Participant, ParticipantRole};
use crate::archive::{Archive, ArchiveError, Result};
use crate::archive::html::sanitize_html;
use mailparse::{addrparse_header, dateparse, parse_mail, DispositionType, MailAddr, MailHeaderMap};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

fn parse_error(error: impl std::fmt::Display) -> ArchiveError {
    ArchiveError::Invalid(format!("MIME parsing failed: {error}"))
}

fn push_mailboxes(
    participants: &mut Vec<Participant>,
    role: ParticipantRole,
    addresses: mailparse::MailAddrList,
) {
    for address in addresses.iter() {
        match address {
            MailAddr::Single(mailbox) => participants.push(Participant {
                role: role.clone(),
                address: mailbox.addr.clone(),
                display_name: mailbox.display_name.clone(),
            }),
            MailAddr::Group(group) => {
                for mailbox in group.addrs.iter() {
                    participants.push(Participant {
                        role: role.clone(),
                        address: mailbox.addr.clone(),
                        display_name: mailbox.display_name.clone(),
                    });
                }
            }
        }
    }
}

fn collect_mime_parts(
    parsed: &mailparse::ParsedMail<'_>,
    attachments: &mut Vec<NewAttachment>,
    plain_text: &mut Vec<String>,
    html_text: &mut Vec<String>,
) -> Result<()> {
    if !parsed.subparts.is_empty() {
        for part in &parsed.subparts {
            collect_mime_parts(part, attachments, plain_text, html_text)?;
        }
        return Ok(());
    }

    let disposition = parsed.get_content_disposition();
    let mime_type = parsed.ctype.mimetype.to_lowercase();
    let filename = disposition.params.get("filename").cloned()
        .or_else(|| parsed.ctype.params.get("name").cloned());
    let is_attachment = filename.is_some()
        || disposition.disposition == DispositionType::Attachment
        || !mime_type.starts_with("text/");

    if is_attachment {
        let bytes = parsed.get_body_raw().map_err(parse_error)?;
        attachments.push(NewAttachment {
            filename: filename.unwrap_or_else(|| "attachment".to_string()),
            mime_type: mime_type.clone(),
            bytes,
        });
    } else if mime_type == "text/plain" {
        let body = parsed.get_body().map_err(parse_error)?;
        if !body.trim().is_empty() { plain_text.push(body); }
    } else if mime_type == "text/html" {
        let body = parsed.get_body().map_err(parse_error)?;
        if !body.trim().is_empty() { html_text.push(body); }
    }
    Ok(())
}

fn looks_like_html(source: &str) -> bool {
    let lower = source.to_ascii_lowercase();
    [
        "<!doctype html", "<html", "<head", "<body", "<div", "<table",
        "<style", "<script", "<meta", "<span", "<br", "<p>", "<p ",
        "<section", "<article",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
}

fn decode_html_entity(entity: &str) -> Option<char> {
    match entity {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" | "#39" => Some('\''),
        "nbsp" => Some(' '),
        "copy" => Some('©'),
        "reg" => Some('®'),
        "ndash" => Some('–'),
        "mdash" => Some('—'),
        "hellip" => Some('…'),
        "bull" => Some('•'),
        "middot" => Some('·'),
        _ => {
            if let Some(hex) = entity.strip_prefix("#x").or_else(|| entity.strip_prefix("#X")) {
                u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
            } else if let Some(decimal) = entity.strip_prefix('#') {
                decimal.parse::<u32>().ok().and_then(char::from_u32)
            } else {
                None
            }
        }
    }
}

fn normalize_body_text(source: &str) -> String {
    let line_endings = source.replace("\r\n", "\n").replace('\r', "\n");
    let mut output = String::with_capacity(line_endings.len());
    let mut pending_newlines = 0usize;
    let mut pending_space = false;

    for character in line_endings.chars() {
        match character {
            '\r' | '\n' => {
                pending_newlines = (pending_newlines + 1).min(2);
                pending_space = false;
            }
            value if value.is_whitespace() => pending_space = true,
            value => {
                if pending_newlines > 0 {
                    if !output.is_empty() {
                        output.push('\n');
                        if pending_newlines > 1 {
                            output.push('\n');
                        }
                    }
                } else if pending_space && !output.is_empty() {
                    output.push(' ');
                }
                output.push(value);
                pending_newlines = 0;
                pending_space = false;
            }
        }
    }

    output.trim().to_string()
}

fn html_to_text(source: &str) -> String {
    let lower = source.to_ascii_lowercase();
    let mut output = String::with_capacity(source.len());
    let mut index = 0usize;
    let mut skipped_tag: Option<String> = None;

    while index < source.len() {
        if let Some(tag) = skipped_tag.as_deref() {
            let closing = format!("</{tag}");
            if let Some(offset) = lower[index..].find(&closing) {
                index += offset;
                skipped_tag = None;
            } else {
                break;
            }
        }

        let remaining = &source[index..];
        if remaining.starts_with("<!--") {
            if let Some(end) = remaining.find("-->") {
                index += end + 3;
                continue;
            }
            break;
        }

        // Doctype declarations and processing instructions are not visible
        // message content.
        if remaining.starts_with("<!") || remaining.starts_with("<?") {
            if let Some(end) = remaining.find('>') {
                index += end + 1;
                continue;
            }
            break;
        }

        let character = remaining.chars().next().expect("index is within source");
        if character == '<' {
            if let Some(end) = remaining.find('>') {
                let contents = remaining[1..end].trim();
                let closing = contents.starts_with('/');
                let tag_name = contents
                    .trim_start_matches('/')
                    .trim_start()
                    .chars()
                    .take_while(|value| value.is_ascii_alphanumeric())
                    .collect::<String>()
                    .to_ascii_lowercase();

                if tag_name.is_empty() {
                    output.push('<');
                    index += 1;
                    continue;
                }

                if !closing
                    && ["head", "style", "script", "noscript", "template", "svg"]
                        .contains(&tag_name.as_str())
                {
                    skipped_tag = Some(tag_name);
                    index += end + 1;
                    continue;
                }

                if tag_name == "br" || tag_name == "hr" {
                    output.push('\n');
                } else if ["p", "div", "section", "article", "header", "footer",
                    "main", "li", "ul", "ol", "tr", "table", "blockquote",
                    "h1", "h2", "h3", "h4", "h5", "h6"]
                    .contains(&tag_name.as_str())
                {
                    if !output.is_empty() && !output.ends_with('\n') {
                        output.push('\n');
                        if closing {
                            output.push('\n');
                        }
                    }
                } else if tag_name == "td" || tag_name == "th" {
                    output.push(' ');
                }

                index += end + 1;
                continue;
            }
            output.push('<');
            index += 1;
            continue;
        }

        if character == '&' {
            if let Some(end) = remaining.find(';') {
                if end <= 12 {
                    if let Some(decoded) = decode_html_entity(&remaining[1..end]) {
                        output.push(decoded);
                        index += end + 1;
                        continue;
                    }
                }
            }
        }

        output.push(character);
        index += character.len_utf8();
    }

    normalize_body_text(&output)
}

fn make_preview(body_text: &str) -> String {
    let single_line = body_text.split_whitespace().collect::<Vec<_>>().join(" ");
    let preview = single_line.chars().take(96).collect::<String>();
    if single_line.chars().count() > 96 {
        format!("{preview}…")
    } else {
        preview
    }
}

fn display_date_time(timestamp: i64) -> (String, String) {
    let days = timestamp.div_euclid(86_400);
    let seconds = timestamp.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z - era * 146_097;
    let year_of_era = (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    year += if month <= 2 { 1 } else { 0 };
    let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let month_name = months[(month - 1) as usize];
    let hour = seconds / 3_600;
    let minute = (seconds % 3_600) / 60;
    let _ = year;
    (
        format!("{day:02} {}", month_name.to_lowercase()),
        format!("{day:02} {month_name}, {hour:02}:{minute:02}"),
    )
}

fn message_id(raw: &[u8], header: Option<String>) -> String {
    let candidate = header.unwrap_or_default().trim().to_string();
    if !candidate.is_empty() {
        if candidate.starts_with('<') && candidate.ends_with('>') { return candidate; }
        return format!("<{}>", candidate.trim_matches(|character| character == '<' || character == '>'));
    }
    let digest = Sha256::digest(raw);
    let hex = digest.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    format!("<{hex}@missive.local>")
}

fn participants_from_headers(parsed: &mailparse::ParsedMail<'_>) -> Result<Vec<Participant>> {
    let mut participants = Vec::new();
    for (header_name, role) in [
        ("From", ParticipantRole::From),
        ("To", ParticipantRole::To),
        ("Cc", ParticipantRole::Cc),
        ("Bcc", ParticipantRole::Bcc),
    ] {
        for header in parsed.headers.get_all_headers(header_name) {
            let addresses = addrparse_header(header).map_err(parse_error)?;
            push_mailboxes(&mut participants, role.clone(), addresses);
        }
    }
    Ok(participants)
}

pub(crate) fn parse_message(
    raw: &[u8],
    unread: bool,
    labels: Vec<(String, String)>,
) -> Result<NewMessage> {
    let parsed = parse_mail(raw).map_err(parse_error)?;
    let headers = &parsed.headers;
    let subject = headers.get_first_value("Subject").unwrap_or_default();
    let id = message_id(raw, headers.get_first_value("Message-ID"));
    let in_reply_to = headers.get_first_value("In-Reply-To")
        .and_then(|value| value.split_whitespace().next().map(str::to_string));
    let references = headers.get_first_value("References").unwrap_or_default();
    let references_list = references.split_whitespace().map(str::to_string).collect::<Vec<_>>();
    let thread_key = references_list.first().cloned()
        .or_else(|| in_reply_to.clone()).unwrap_or_else(|| id.clone());

    let sent_at_unix = headers.get_first_value("Date")
        .and_then(|date| dateparse(&date).ok())
        .unwrap_or_else(|| SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64);
    let (display_date, display_time) = display_date_time(sent_at_unix);

    let participants = participants_from_headers(&parsed)?;
    let mut attachments = Vec::new();
    let mut plain_text = Vec::new();
    let mut html_text = Vec::new();
    collect_mime_parts(&parsed, &mut attachments, &mut plain_text, &mut html_text)?;
    let sanitized_html = html_text
        .iter()
        .filter_map(|html| {
            sanitize_html(html).ok().map(|safe| {
                let blocked_remote_images = safe.blocked_remote();
                let mut sanitized = safe.as_str().to_string();
                if blocked_remote_images > 0 {
                    let image_label = if blocked_remote_images == 1 {
                        "image"
                    } else {
                        "images"
                    };
                    sanitized.push_str(&format!(
                        "<p><strong>Remote images blocked</strong> — Missive blocked {blocked_remote_images} remote {image_label} to protect your privacy. Some parts of this message may not be visible.</p>"
                    ));
                }
                sanitized
            })
        })
        .filter(|html| !html.is_empty())
        .collect::<Vec<_>>();
    let body_html = if sanitized_html.is_empty() {
        None
    } else {
        Some(sanitized_html.join("\n"))
    };
    let body_text = if plain_text.is_empty() {
        html_text.iter().map(|html| html_to_text(html)).collect::<Vec<_>>().join("\n\n")
    } else {
        plain_text
            .iter()
            .map(|plain| {
                if looks_like_html(plain) {
                    html_to_text(plain)
                } else {
                    normalize_body_text(plain)
                }
            })
            .filter(|plain| !plain.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    };
    let preview = make_preview(&body_text);

    let header_values = parsed.headers.iter()
        .map(|header| (header.get_key().to_ascii_lowercase(), Value::String(header.get_value())))
        .collect::<BTreeMap<_, _>>();
    let mut header_object = Map::new();
    for (key, value) in header_values { header_object.insert(key, value); }
    let headers_json = json!({
        "headers": header_object,
        "mime": {
            "content_type": parsed.ctype.mimetype,
            "part_count": parsed.parts().count(),
            "attachment_count": attachments.len()
        },
        "authentication": {
            "authentication_results": headers.get_first_value("Authentication-Results"),
            "dkim_signature": headers.get_first_value("DKIM-Signature")
        }
    }).to_string();

    Ok(NewMessage {
        message_id: id,
        in_reply_to,
        thread_key,
        sent_at_unix,
        display_date,
        display_time,
        subject,
        preview,
        body_text,
        body_html,
        unread,
        headers_json,
        raw_mime: raw.to_vec(),
        participants,
        labels,
        attachments,
    })
}

impl Archive {
    pub fn ingest_mime(
        &mut self,
        raw: &[u8],
        unread: bool,
        labels: Vec<(String, String)>,
    ) -> Result<i64> {
        let message = parse_message(raw, unread, labels)?;
        self.ingest(&message)
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_extraction_ignores_styles_scripts_and_decodes_entities() {
        let html = concat!(
            "<!doctype html><html><head>",
            "<style>body { margin: 0; color: red; }</style>",
            "</head><body><p>Hello&nbsp;&amp; welcome</p>",
            "<div>Second line</div><script>window.alert('ignore');</script>",
            "</body></html>"
        );

        assert_eq!(html_to_text(html), "Hello & welcome\n\nSecond line");
    }

    #[test]
    fn html_inside_a_plain_text_part_is_extracted_as_readable_text() {
        let raw = concat!(
            "From: sender@example.test\r\n",
            "Subject: HTML notification\r\n",
            "Message-ID: <html-notification@example.test>\r\n",
            "Date: Sun, 20 Dec 2026 10:00:00 +0000\r\n",
            "Content-Type: text/plain; charset=UTF-8\r\n",
            "\r\n",
            "<html><head><style>body{margin:0;padding:0}</style></head>",
            "<body><p>Welcome to Missive.</p><p>A quiet inbox.</p></body></html>"
        );

        let message = parse_message(raw.as_bytes(), true, Vec::new()).unwrap();
        assert_eq!(message.body_text, "Welcome to Missive.\n\nA quiet inbox.");
        assert_eq!(message.preview, "Welcome to Missive. A quiet inbox.");
        assert!(!message.preview.contains("margin"));
        assert!(!message.preview.contains("<"));
    }

    #[test]
    fn html_mime_parts_keep_only_sanitized_markup_for_rendering() {
        let raw = concat!(
            "From: sender@example.test\r\n",
            "Subject: HTML notification\r\n",
            "Message-ID: <safe-html@example.test>\r\n",
            "Content-Type: text/html; charset=UTF-8\r\n",
            "\r\n",
            "<html><body><p onclick=\"steal()\">Welcome</p>",
            "<script>alert(1)</script>",
            "<a href=\"javascript:alert(1)\">open</a>",
            "<img src=\"https://tracker.example/pixel.gif\"></body></html>"
        );

        let message = parse_message(raw.as_bytes(), true, Vec::new()).unwrap();
        let html = message.body_html.expect("sanitized HTML should be retained");
        assert!(html.contains("Welcome"));
        assert!(!html.contains("onclick"));
        assert!(!html.contains("<script"));
        assert!(!html.contains("javascript:"));
        assert!(!html.contains("tracker.example"));
        assert!(html.contains("Remote images blocked"));
        assert!(html.contains("blocked 1 remote image"));
        assert!(message.body_text.contains("Welcome"));
    }

    #[test]
    fn previews_collapse_line_breaks_before_truncation() {
        assert_eq!(
            make_preview("A first line.\nA second line.\n\nA third line."),
            "A first line. A second line. A third line."
        );
    }
}
