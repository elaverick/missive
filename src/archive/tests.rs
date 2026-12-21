use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

fn temporary_root() -> std::path::PathBuf {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    std::env::temp_dir().join(format!("missive-archive-{}-{nonce}", std::process::id()))
}

#[test]
fn schema_migrates_and_seeds_the_original_inbox() {
    let root = temporary_root();
    let mut archive = Archive::open(root.join("archive.sqlite3"), root.join("blobs")).unwrap();
    let foreign_keys: i64 = archive.connection.pragma_query_value(None, "foreign_keys", |row| row.get(0)).unwrap();
    let journal_mode: String = archive.connection.pragma_query_value(None, "journal_mode", |row| row.get(0)).unwrap();
    let synchronous: i64 = archive.connection.pragma_query_value(None, "synchronous", |row| row.get(0)).unwrap();
    assert_eq!(foreign_keys, 1);
    assert_eq!(journal_mode.to_lowercase(), "wal");
    assert_eq!(synchronous, 2);
    assert!(archive.connection.prepare("SELECT body_html FROM messages").is_ok());
    assert_eq!(archive.seed_if_empty().unwrap(), 11);
    assert_eq!(archive.seed_if_empty().unwrap(), 0);
    let messages = archive.list_messages().unwrap();
    assert_eq!(messages.len(), 11);
    assert_eq!(messages[0].subject, "notes on silence");
    assert_eq!(messages[0].sender_name, "John Benson");
    assert_eq!(messages.iter().filter(|message| message.unread).count(), 7);
    let attachment_count: i64 = archive.connection.query_row("SELECT count(*) FROM attachments", [], |row| row.get(0)).unwrap();
    assert_eq!(attachment_count, 1);
    let report = archive.integrity_check().unwrap();
    assert_eq!(report.sqlite, "ok");
    assert_eq!(report.foreign_key_violations, 0);
    assert!(report.fts_consistent);
    drop(archive);

    let mut reopened = Archive::open(root.join("archive.sqlite3"), root.join("blobs")).unwrap();
    assert_eq!(reopened.message_count().unwrap(), 11);
    assert_eq!(reopened.seed_if_empty().unwrap(), 0);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn fts_search_ranks_prose_and_applies_exact_sender_and_date_filters() {
    let root = temporary_root();
    let mut archive = Archive::open_in_memory(root.join("blobs")).unwrap();
    archive.seed_if_empty().unwrap();

    let query = SearchQuery::parse("\"quietude\" from:j.benson@archival.co after:2026-11-01");
    let hits = archive.search(&query).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].subject, "notes on silence");
    assert!(hits[0].snippet.as_deref().unwrap_or_default().contains("quietude"));

    let thread_query = SearchQuery::parse("thread:<notes-on-silence-20261114@missive.local>");
    let thread_hits = archive.search(&thread_query).unwrap();
    assert_eq!(thread_hits.len(), 1);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn upsert_replaces_fts_content_and_failed_ingestion_rolls_back_index_rows() {
    let root = temporary_root();
    let mut archive = Archive::open_in_memory(root.join("blobs")).unwrap();
    let mut message = crate::archive::samples::sample_messages().remove(0);
    archive.ingest(&message).unwrap();
    assert_eq!(archive.search(&SearchQuery::parse("quietude")).unwrap().len(), 1);

    message.body_text = "A completely different meadow awaits.".into();
    archive.ingest(&message).unwrap();
    assert_eq!(archive.message_count().unwrap(), 1);
    assert!(archive.search(&SearchQuery::parse("quietude")).unwrap().is_empty());
    assert_eq!(archive.search(&SearchQuery::parse("meadow")).unwrap().len(), 1);

    let mut invalid = crate::archive::samples::sample_messages().remove(1);
    invalid.labels.push(("unexpected".into(), "invalid".into()));
    assert!(archive.ingest(&invalid).is_err());
    assert_eq!(archive.message_count().unwrap(), 1);
    assert!(archive.search(&SearchQuery::parse("preliminary")).unwrap().is_empty());
    assert!(archive.integrity_check().unwrap().fts_consistent);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn content_store_deduplicates_and_verifies_blobs() {
    let root = temporary_root();
    let store = ContentStore::new(root.clone());
    let first = store.put(b"quietly stored correspondence").unwrap();
    let second = store.put(b"quietly stored correspondence").unwrap();
    assert_eq!(first.sha256, second.sha256);
    assert_eq!(first.relative_path, second.relative_path);
    assert_eq!(store.read(&first.sha256).unwrap(), b"quietly stored correspondence");
    assert!(store.read("not-a-hash").is_err());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn orphan_blob_collection_only_removes_unreferenced_files() {
    let root = temporary_root();
    let mut archive = Archive::open_in_memory(root.join("blobs")).unwrap();
    archive.seed_if_empty().unwrap();
    archive.blobs.put(b"orphaned blob").unwrap();
    let report = archive.collect_orphan_blobs().unwrap();
    assert_eq!(report.removed, 1);
    assert_eq!(report.failures.len(), 0);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn rfc822_parser_unfolds_headers_and_extracts_the_text_body() {
    let parsed = super::ingest::parse_rfc822(
        b"From: Jane Example <jane@example.test>\r\nSubject: a quiet\r\n continuation\r\n\r\nHello there."
    ).unwrap();
    assert_eq!(parsed.headers["from"], "Jane Example <jane@example.test>");
    assert_eq!(parsed.headers["subject"], "a quiet continuation");
    assert_eq!(parsed.body, "Hello there.");
}


#[test]
fn raw_mime_ingestion_extracts_participants_body_and_binary_attachments() {
    let root = temporary_root();
    let mut archive = Archive::open_in_memory(root.join("blobs")).unwrap();
    let raw = concat!(
        "From: Clara Vance <clara@fieldwork.studio>\r\n",
        "To: Julian Vance <j.vance@archival.net>\r\n",
        "Cc: Studio Group: editor@example.test, archive@example.test;\r\n",
        "Subject: MIME archive study\r\n",
        "Message-ID: <mime-study@example.test>\r\n",
        "Date: Thu, 12 Nov 2026 16:18:00 +0000\r\n",
        "MIME-Version: 1.0\r\n",
        "Content-Type: multipart/mixed; boundary=boundary42\r\n",
        "\r\n",
        "--boundary42\r\n",
        "Content-Type: text/plain; charset=UTF-8\r\n",
        "Content-Transfer-Encoding: quoted-printable\r\n",
        "\r\n",
        "The eastern approach is ready.\r\n",
        "--boundary42\r\n",
        "Content-Type: application/octet-stream; name=study.bin\r\n",
        "Content-Disposition: attachment; filename=study.bin\r\n",
        "Content-Transfer-Encoding: base64\r\n",
        "\r\n",
        "AQIDBA==\r\n",
        "--boundary42--\r\n"
    ).as_bytes();
    archive.ingest_mime(raw, true, vec![("folder".into(), "inbox".into())]).unwrap();

    let messages = archive.list_messages().unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].subject, "mime archive study");
    assert_eq!(messages[0].sender_address, "clara@fieldwork.studio");
    assert_eq!(messages[0].body_text, "The eastern approach is ready.");
    assert_eq!(messages[0].display_time, "12 Nov, 16:18");

    let participant_count: i64 = archive.connection.query_row(
        "SELECT count(*) FROM participants WHERE role='cc'", [], |row| row.get(0)
    ).unwrap();
    assert_eq!(participant_count, 2);
    let (sha, filename): (String, String) = archive.connection.query_row(
        "SELECT sha256, filename FROM attachments LIMIT 1", [], |row| Ok((row.get(0)?, row.get(1)?))
    ).unwrap();
    assert_eq!(filename, "study.bin");
    assert_eq!(archive.read_blob(&sha).unwrap(), vec![1, 2, 3, 4]);
    assert_eq!(archive.read_raw_message("<mime-study@example.test>").unwrap().as_slice(), raw);
    assert_eq!(archive.search(&SearchQuery::parse("eastern approach")).unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn sanitized_html_is_persisted_and_returned_with_message_records() {
    let root = temporary_root();
    let mut archive = Archive::open_in_memory(root.join("blobs")).unwrap();
    let raw = concat!(
        "From: sender@example.test\r\n",
        "Subject: HTML archive\r\n",
        "Message-ID: <html-archive@example.test>\r\n",
        "Content-Type: text/html; charset=UTF-8\r\n",
        "\r\n",
        "<html><body><p onclick=\"bad()\">A quiet message</p>",
        "<img src=\"https://tracker.example/pixel.gif\"></body></html>"
    );
    archive.ingest_mime(raw.as_bytes(), true, Vec::new()).unwrap();

    let listed = archive.list_messages().unwrap();
    assert_eq!(listed.len(), 1);
    let html = listed[0].body_html.as_deref().expect("HTML should survive the archive round trip");
    assert!(html.contains("A quiet message"));
    assert!(!html.contains("onclick"));
    assert!(html.contains("https://tracker.example/pixel.gif"));

    let searched = archive.search(&SearchQuery::parse("quiet message")).unwrap();
    assert_eq!(searched.len(), 1);
    assert_eq!(searched[0].body_html.as_deref(), Some(html));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn reparsing_existing_messages_replaces_legacy_html_previews_and_preserves_state() {
    let root = temporary_root();
    let database_path = root.join("archive.sqlite3");
    let blob_root = root.join("blobs");
    let mut archive = Archive::open(&database_path, blob_root.clone()).unwrap();
    let mut message = crate::archive::samples::sample_messages().remove(0);
    let message_id = message.message_id.clone();

    message.raw_mime = format!(
        concat!(
            "From: Jane Example <jane@example.test>\r\n",
            "To: Julian Vance <julian@example.test>\r\n",
            "Subject: HTML notification\r\n",
            "Message-ID: {}\r\n",
            "Date: Sun, 20 Dec 2026 10:00:00 +0000\r\n",
            "Content-Type: text/html; charset=UTF-8\r\n",
            "\r\n",
            "<html><head><style>body{{margin:0;padding:0}}</style></head>",
            "<body><p>Welcome to Missive.</p><p>A quiet inbox.</p>",
            "<img src=\"https://tracker.example/upgrade.gif\"></body></html>"
        ),
        message_id
    )
    .into_bytes();
    message.body_text = "body{margin:0;padding:0} Welcome to Missive. A quiet inbox.".into();
    message.preview = "body{margin:0;padding:0} Welcome to Missive.".into();
    message.unread = true;

    archive.ingest(&message).unwrap();
    assert!(archive.list_messages().unwrap()[0].preview.contains("margin"));

    // Simulate an existing v4 archive where ingestion removed external image
    // URLs from the stored fragment. The v5 migration reprocesses original MIME
    // and retains only sanitizer-approved URLs for explicit, later consent.
    archive.connection.pragma_update(None, "user_version", 4_i64).unwrap();
    drop(archive);

    let archive = Archive::open(&database_path, blob_root).unwrap();
    let refreshed = archive.list_messages().unwrap();
    assert_eq!(refreshed.len(), 1);
    assert_eq!(refreshed[0].body_text, "Welcome to Missive.\n\nA quiet inbox.");
    assert_eq!(refreshed[0].preview, "Welcome to Missive. A quiet inbox.");
    assert!(refreshed[0].unread);
    let stored_html = refreshed[0].body_html.as_deref().expect("HTML should be rebuilt during v5 migration");
    assert!(stored_html.contains("https://tracker.example/upgrade.gif"));
    assert!(!stored_html.contains("Remote images blocked"));
    let version: i64 = archive.connection.pragma_query_value(None, "user_version", |row| row.get(0)).unwrap();
    assert_eq!(version, 5);

    let inbox_labels: i64 = archive.connection.query_row(
        "SELECT count(*) FROM labels WHERE kind='folder' AND value='inbox'",
        [],
        |row| row.get(0),
    ).unwrap();
    assert_eq!(inbox_labels, 1);

    drop(archive);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn thread_key_uses_the_oldest_references_identifier() {
    let refs = vec!["<root@example.test>".into(), "<parent@example.test>".into()];
    assert_eq!(compute_thread_key("<reply@example.test>", Some("<parent@example.test>"), &refs), "<root@example.test>");
    assert_eq!(compute_thread_key("<first@example.test>", None, &[]), "<first@example.test>");
}
