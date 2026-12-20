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
fn thread_key_uses_the_oldest_references_identifier() {
    let refs = vec!["<root@example.test>".into(), "<parent@example.test>".into()];
    assert_eq!(compute_thread_key("<reply@example.test>", Some("<parent@example.test>"), &refs), "<root@example.test>");
    assert_eq!(compute_thread_key("<first@example.test>", None, &[]), "<first@example.test>");
}
