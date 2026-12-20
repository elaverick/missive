use crate::archive::{ArchiveError, Result};
use crate::archive::model::BlobRef;
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug)]
pub struct ContentStore { root: PathBuf }

impl ContentStore {
    pub fn new(root: impl Into<PathBuf>) -> Self { Self { root: root.into() } }
    pub fn root(&self) -> &Path { &self.root }

    pub fn put(&self, bytes: &[u8]) -> Result<BlobRef> {
        let digest = Sha256::digest(bytes);
        let sha256 = digest.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
        let relative_path = format!("{}/{}/{}", &sha256[0..2], &sha256[2..4], sha256);
        let destination = self.root.join(&relative_path);
        if destination.exists() {
            let existing = self.read(&sha256)?;
            if existing != bytes {
                return Err(ArchiveError::Invalid("content-addressed blob contents do not match their digest".into()));
            }
            return Ok(BlobRef { sha256, byte_len: bytes.len() as u64, relative_path });
        }

        let parent = destination.parent().ok_or_else(|| ArchiveError::Invalid("invalid CAS path".into()))?;
        fs::create_dir_all(parent)?;
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temporary = parent.join(format!(".{}.{}.{}.tmp", sha256, std::process::id(), sequence));
        let mut file = OpenOptions::new().write(true).create_new(true).open(&temporary)?;
        if let Err(error) = file.write_all(bytes).and_then(|_| file.sync_all()) {
            let _ = fs::remove_file(&temporary);
            return Err(error.into());
        }
        drop(file);
        if let Err(error) = fs::rename(&temporary, &destination) {
            let _ = fs::remove_file(&temporary);
            if !destination.exists() { return Err(error.into()); }
        }
        Ok(BlobRef { sha256, byte_len: bytes.len() as u64, relative_path })
    }

    pub fn read(&self, sha256: &str) -> Result<Vec<u8>> {
        validate_hash(sha256)?;
        let relative = format!("{}/{}/{}", &sha256[0..2], &sha256[2..4], sha256);
        let mut file = fs::File::open(self.root.join(relative))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        let actual = Sha256::digest(&bytes);
        let actual = actual.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
        if actual != sha256 { return Err(ArchiveError::Invalid("CAS blob failed SHA-256 verification".into())); }
        Ok(bytes)
    }
}

pub(crate) fn validate_hash(value: &str) -> Result<()> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(ArchiveError::Invalid("expected a 64-character SHA-256 digest".into()));
    }
    Ok(())
}
