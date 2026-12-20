use crate::archive::model::{NewAttachment, NewMessage, Participant, ParticipantRole};
use crate::archive::{Archive, ArchiveError, Result};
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

fn html_to_text(source: &str) -> String {
    let mut output = String::with_capacity(source.len());
    let mut inside_tag = false;
    for character in source.chars() {
        match character {
            '<' => { inside_tag = true; output.push(' '); }
            '>' => inside_tag = false,
            _ if !inside_tag => output.push(character),
            _ => {}
        }
    }
    output.split_whitespace().collect::<Vec<_>>().join(" ")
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
    let sender_text = participants.iter()
        .filter(|participant| participant.role == ParticipantRole::From)
        .map(|participant| match participant.display_name.as_deref() {
            Some(name) => format!("{name} <{}>", participant.address),
            None => participant.address.clone(),
        }).collect::<Vec<_>>().join(", ");

    let mut attachments = Vec::new();
    let mut plain_text = Vec::new();
    let mut html_text = Vec::new();
    collect_mime_parts(&parsed, &mut attachments, &mut plain_text, &mut html_text)?;
    let body_text = if plain_text.is_empty() {
        html_text.iter().map(|html| html_to_text(html)).collect::<Vec<_>>().join("\n\n")
    } else {
        plain_text.join("\n\n")
    };
    let body_preview = body_text.chars().take(96).collect::<String>();
    let preview = if body_text.chars().count() > 96 {
        format!("{body_preview}…")
    } else {
        body_preview
    };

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
