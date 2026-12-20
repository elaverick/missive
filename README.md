# Missive

A native Rust desktop email client UI prototype, inspired by the supplied Missive concept.

## Current scope

This stage is deliberately UI-only. The inbox uses local sample messages; no mail account, network access, or email protocol integration is configured.

## Run locally

```sh
cargo run
```

## Verify

```sh
cargo fmt --check
cargo test
cargo build --release
```

The app uses [eframe/egui](https://github.com/emilk/egui) for a custom-drawn, frameless desktop window. Native window controls are replaced by subtle custom controls in the upper-right corner.
