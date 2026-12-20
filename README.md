# Missive

A calm native desktop email client with a local-first message archive.

## Local archive

Missive stores message state and searchable metadata in SQLite. Raw RFC 822/MIME messages and binary attachments are stored separately in a SHA-256 content-addressed directory. SQLite retains their hashes, byte sizes, MIME metadata and relative paths rather than large binary payloads.

The archive enables foreign keys, WAL journaling, a five-second busy timeout and full synchronous durability. Schema migrations are tracked with `PRAGMA user_version`. Search uses an external-content FTS5 index alongside relational participant and label tables. Search terms are compiled into parameterized FTS and SQL predicates; raw SQL is never accepted from the search field.

On first launch, the eleven original sample messages are inserted into the local archive. Subsequent launches load those records from SQLite. The sample landscape message includes a separate content-addressed attachment.

## Local data

The application creates its archive in the platform's user data directory:

- Windows: `%LOCALAPPDATA%/Missive`
- macOS: `~/Library/Application Support/Missive`
- Linux: `$XDG_DATA_HOME/missive`, or `~/.local/share/missive`

The directory contains `archive.sqlite3` and the sharded `blobs` directory.

## Run and verify

```sh
cargo run --locked
cargo test --all-targets --locked
cargo build --release --locked
```

Maintenance operations are exposed separately from message ingestion: FTS rebuild/optimization, SQLite integrity checks, vacuuming and orphan-blob collection.
