use crate::archive::model::{NewAttachment, NewMessage, Participant, ParticipantRole};
use serde_json::json;

fn rfc_date(timestamp: i64, time: &str) -> String {
    let (weekday, day, month) = match timestamp {
        1_794_645_720 => ("Sat", 14, "Nov"),
        1_794_500_280 => ("Thu", 12, "Nov"),
        1_794_395_100 => ("Wed", 11, "Nov"),
        1_794_216_600 => ("Mon", 9, "Nov"),
        1_794_147_720 => ("Sun", 8, "Nov"),
        1_794_046_440 => ("Sat", 7, "Nov"),
        1_793_868_660 => ("Thu", 5, "Nov"),
        1_793_711_220 => ("Tue", 3, "Nov"),
        1_793_524_320 => ("Sun", 1, "Nov"),
        1_793_288_520 => ("Thu", 29, "Oct"),
        _ => ("Tue", 27, "Oct"),
    };
    format!("{weekday}, {day:02} {month} 2026 {time}:00 +0000")
}

fn sample(
    slug: &str, sender: &str, address: &str, subject: &str, preview: &str,
    date: &str, time: &str, timestamp: i64, paragraphs: &[&str], unread: bool,
) -> NewMessage {
    let body_text = paragraphs.join("\n\n");
    let message_id = format!("<{slug}@missive.local>");
    let from_header = format!("{sender} <{address}>");
    let to_header = "Julian Vance <j.vance@archival.net>";
    let date_header = rfc_date(timestamp, time);
    let raw_mime = format!(
        "From: {from_header}\r\nTo: {to_header}\r\nSubject: {subject}\r\nMessage-ID: {message_id}\r\nDate: {date_header}\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n{body_text}"
    ).into_bytes();
    let headers_json = json!({
        "headers": { "from": from_header, "to": to_header, "subject": subject, "message_id": message_id, "date": date_header },
        "mime": { "content_type": "text/plain; charset=UTF-8", "transfer_encoding": "8bit", "parts": 1 },
        "authentication": { "spf": "sample", "dkim": "sample", "dmarc": "sample" }
    }).to_string();
    let mut display_parts = date.split_whitespace();
    let day = display_parts.next().unwrap_or_default();
    let month = display_parts.next().unwrap_or_default();
    let mut month_chars = month.chars();
    let display_month = month_chars.next().map(|first| format!("{}{}", first.to_uppercase(), month_chars.as_str())).unwrap_or_default();
    NewMessage {
        message_id: message_id.clone(),
        in_reply_to: None,
        thread_key: message_id,
        sent_at_unix: timestamp,
        display_date: date.to_lowercase(),
        display_time: format!("{day} {display_month}, {time}"),
        subject: subject.to_string(),
        preview: preview.to_string(),
        body_text,
        body_html: None,
        unread,
        headers_json,
        raw_mime,
        participants: vec![
            Participant { role: ParticipantRole::From, address: address.to_string(), display_name: Some(sender.to_string()) },
            Participant { role: ParticipantRole::To, address: "j.vance@archival.net".to_string(), display_name: Some("Julian Vance".to_string()) },
        ],
        labels: vec![("folder".to_string(), "inbox".to_string())],
        attachments: Vec::new(),
    }
}

pub fn sample_messages() -> Vec<NewMessage> {
    let mut messages = vec![
        sample("notes-on-silence-20261114", "John Benson", "j.benson@archival.co", "notes on silence",
            "the quiet hour is beginning, a slow pause in the routine...", "14 nov", "08:42", 1_794_645_720,
            &[
                "We should consider the space between thoughts. The interface we inhabit ought to reflect this quietude—undisturbed by notifications, unrestrained by urgency.",
                "I have compiled the initial notes on environmental silence and minimal digital workspaces. Let us discuss how to cultivate this stillness.",
                "Warmly,\nJohn"
            ], true),
        sample("landscape-project-20261112", "Clara Vance", "clara@fieldwork.studio", "the landscape project",
            "attached are the preliminary site studies and sketches...", "12 nov", "16:18", 1_794_500_280,
            &[
                "I've attached the preliminary site studies and a first set of sketches for the landscape project.",
                "The eastern approach feels especially promising. There is a nice balance between the existing trees and the open space.",
                "Best,\nClara"
            ], true),
        sample("archival-correspondence-20261111", "Arthur Pendleton", "arthur@pendleton.org", "archival correspondence",
            "reviewing the early transcriptions from the archive...", "11 nov", "11:05", 1_794_395_100,
            &[
                "I've been reviewing the early transcriptions from the archive. A few of the letters offer a rather different account of the original project.",
                "I'll send across my annotations once I've checked the remaining references.",
                "Regards,\nArthur"
            ], true),
        sample("morning-light-20261109", "Elena Rostova", "elena@atelier.example", "morning light",
            "some notes on the natural illumination of the workspace...", "09 nov", "09:30", 1_794_216_600,
            &[
                "Some notes on the natural illumination of the workspace.",
                "The morning light changes the room entirely. I'd like to preserve that softness in the next set of material studies.",
                "Elena"
            ], true),
        sample("tactile-prototypes-20261108", "Liam Asher", "liam@objects.example", "tactile prototypes",
            "initial material studies of the linen-textured cover...", "08 nov", "14:22", 1_794_147_720,
            &[
                "The initial material studies of the linen-textured cover are ready.",
                "I've kept the palette restrained and focused on the feel of the surface rather than introducing additional detailing.",
                "Liam"
            ], true),
        sample("field-recordings-20261107", "Hannah Choi", "hannah@fieldnotes.example", "field recordings",
            "audio drafts from the coastal clearing...", "07 nov", "10:14", 1_794_046_440,
            &[
                "The audio drafts from the coastal clearing are ready for a first listen.",
                "There is a beautiful stretch of almost complete stillness in the middle. I think it belongs in the final edit.",
                "All the best,\nHannah"
            ], true),
        sample("reading-room-schedule-20261105", "Marcus Voas", "m.voas@readingroom.example", "reading room schedule",
            "reserving the north alcove for the winter term...", "05 nov", "08:51", 1_793_868_660,
            &[
                "I'm reserving the north alcove for the winter term.",
                "The room is available on the dates we discussed. Let me know if you would like me to hold the adjoining table as well.",
                "Marcus"
            ], true),
        sample("typography-review-20261103", "Sophia Lind", "sophia@type.example", "typography review",
            "notes on the restrained serif specimen...", "03 nov", "13:07", 1_793_711_220,
            &[
                "A few notes on the restrained serif specimen. The proportions are working beautifully.",
                "Sophia"
            ], false),
        sample("archival-paper-inquiry-20261101", "Thomas Keller", "thomas@paper.example", "archival paper inquiry",
            "a short update from the paper conservator...", "01 nov", "09:12", 1_793_524_320,
            &[
                "A short update from the paper conservator. The samples should be with you shortly.",
                "Thomas"
            ], false),
        sample("studio-visit-20261029", "Mira Solberg", "mira@studio.example", "studio visit",
            "looking forward to seeing the finished space...", "29 oct", "15:42", 1_793_288_520,
            &[
                "Looking forward to seeing the finished space next week.",
                "Mira"
            ], false),
        sample("monthly-collection-notes-20261027", "The Archive", "notes@archive.example", "monthly collection notes",
            "this month's additions to the reference collection...", "27 oct", "08:16", 1_793_088_960,
            &[
                "This month's additions to the reference collection are now catalogued.",
                "The Archive"
            ], false),
    ];

    let landscape = messages.iter_mut().find(|message| message.subject == "the landscape project").unwrap();
    landscape.attachments.push(NewAttachment {
        filename: "eastern-approach-study.txt".to_string(),
        mime_type: "text/plain; charset=UTF-8".to_string(),
        bytes: b"Landscape project - eastern approach\nPreliminary site study\n\nExisting tree line retained. Open space preserved along the southern edge.\n".to_vec(),
    });
    let boundary = "missive-sample-boundary";
    let body = landscape.body_text.clone();
    let from = "Clara Vance <clara@fieldwork.studio>";
    let date_header = rfc_date(1_794_500_280, "16:18");
    landscape.raw_mime = format!(
        "From: {from}\r\nTo: Julian Vance <j.vance@archival.net>\r\nSubject: the landscape project\r\nMessage-ID: {}\r\nDate: {date_header}\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"{boundary}\"\r\n\r\n--{boundary}\r\nContent-Type: text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n{body}\r\n--{boundary}\r\nContent-Type: text/plain; charset=UTF-8; name=\"eastern-approach-study.txt\"\r\nContent-Disposition: attachment; filename=\"eastern-approach-study.txt\"\r\nContent-Transfer-Encoding: 7bit\r\n\r\nLandscape project - eastern approach\nPreliminary site study\n\nExisting tree line retained. Open space preserved along the southern edge.\r\n--{boundary}--",
        landscape.message_id
    ).into_bytes();
    landscape.headers_json = json!({
        "headers": { "from": from, "to": "Julian Vance <j.vance@archival.net>", "subject": "the landscape project", "message_id": landscape.message_id, "date": date_header },
        "mime": { "content_type": "multipart/mixed", "parts": 2, "attachment_count": 1 },
        "authentication": { "spf": "sample", "dkim": "sample", "dmarc": "sample" }
    }).to_string();
    messages
}
