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

## Microsoft Graph (Outlook and Hotmail)

Missive can connect a personal Microsoft account through Microsoft Graph. Sign-in uses the OS default browser and the OAuth 2.0 authorization-code flow with PKCE. Missive does not collect the Microsoft password, and access/refresh tokens remain in process memory only; they are discarded when Missive exits or the account is disconnected.

### One-time Microsoft app registration

For local development, create an app registration in the Microsoft Entra admin centre:

1. Choose **Personal Microsoft accounts only** as the supported account type.
2. Under **Authentication**, add the **Mobile and desktop applications** platform and register `http://localhost` as its redirect URI.
3. Enable **Allow public client flows**. Do not create a client secret; this is a native public client.
4. Add the delegated Microsoft Graph permissions `User.Read` and `Mail.Read`.

### Build configuration

The published application receives its Application (client) ID from the repository-level GitHub Actions **Variable** named `MISSIVE_MICROSOFT_CLIENT_ID`. Configure it under **Repository Settings → Secrets and variables → Actions → Variables**. This is public OAuth configuration, not a secret: it is embedded in the release executable and must not be stored as a client secret.

For local development, set the same environment variable before building/running Missive:

PowerShell:

```powershell
$env:MISSIVE_MICROSOFT_CLIENT_ID = "<application-client-id>"
cargo run
```

macOS / Linux:

```sh
MISSIVE_MICROSOFT_CLIENT_ID="<application-client-id>" cargo run
```

The build embeds the value using Rust's `option_env!`. A runtime environment-variable override is also supported, so an existing local setup can continue to supply the ID when launching the application.

In Missive, open **Settings → Accounts → + link another account**, choose **Microsoft Graph**, and select **continue with Microsoft**. Authentication takes place in the default browser; the browser controls its own address bar and menus, so Missive cannot reliably make that external browser window chromeless.

The first sync currently fetches up to 25 newest Inbox messages. Graph returns the original MIME message, which Missive feeds into its existing SQLite archive and content-addressed attachment store. The delegated permissions requested are read-only (`User.Read` and `Mail.Read`, plus `offline_access` for token renewal); sending and mailbox modification are not requested.

## Run and verify

```sh
cargo run --locked
cargo test --all-targets --locked
cargo build --release --locked
```

Maintenance operations are exposed separately from message ingestion: FTS rebuild/optimization, SQLite integrity checks, vacuuming and orphan-blob collection.
