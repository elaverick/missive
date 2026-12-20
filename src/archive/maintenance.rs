use crate::archive::cas::ContentStore;
use crate::archive::model::{GarbageCollectionReport, IntegrityReport};
use crate::archive::Result;
use rusqlite::Connection;
use std::collections::HashSet;
use std::fs;

pub(crate) fn integrity_check(connection: &mut Connection) -> Result<IntegrityReport> {
    let sqlite: String = connection.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    let violations = connection.prepare("PRAGMA foreign_key_check")?
        .query_map([], |_| Ok(()))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let foreign_key_violations = violations.len();
    let fts_consistent = crate::archive::index::verify(connection)?;
    Ok(IntegrityReport { sqlite, foreign_key_violations, fts_consistent })
}

pub(crate) fn vacuum(connection: &Connection) -> Result<()> {
    connection.execute_batch("PRAGMA optimize; VACUUM;")?;
    Ok(())
}

pub(crate) fn collect_orphan_blobs(connection: &Connection, store: &ContentStore) -> Result<GarbageCollectionReport> {
    let mut referenced = HashSet::new();
    {
        let mut statement = connection.prepare("SELECT raw_relative_path FROM messages UNION SELECT relative_path FROM attachments")?;
        for path in statement.query_map([], |row| row.get::<_, String>(0))? { referenced.insert(path?); }
    }
    let mut report = GarbageCollectionReport::default();
    if !store.root().exists() { return Ok(report); }
    for first in fs::read_dir(store.root())? {
        let first = first?;
        if !first.file_type()?.is_dir() { continue; }
        for second in fs::read_dir(first.path())? {
            let second = second?;
            if !second.file_type()?.is_dir() { continue; }
            for entry in fs::read_dir(second.path())? {
                let entry = entry?;
                if !entry.file_type()?.is_file() { continue; }
                let path = entry.path();
                if path.extension().is_some_and(|extension| extension == "tmp") { continue; }
                report.scanned += 1;
                let relative = path.strip_prefix(store.root()).unwrap_or(&path)
                    .to_string_lossy().replace('\\', "/");
                if !referenced.contains(&relative) {
                    match fs::metadata(&path).and_then(|metadata| {
                        let size = metadata.len();
                        fs::remove_file(&path).map(|_| size)
                    }) {
                        Ok(size) => { report.removed += 1; report.bytes_reclaimed += size; }
                        Err(error) => report.failures.push(format!("{}: {error}", path.display())),
                    }
                }
            }
        }
    }
    Ok(report)
}
