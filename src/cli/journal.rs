//! Keep an operation identifier and a request fingerprint across a disconnect.
//! No title, file, credential, origin, package or receipt goes into this file.
use crate::{Error, Result, digest};
use serde_json::{Value, json};
use std::{fs, io::Write, path::PathBuf};
use uuid::Uuid;

pub(super) struct Pending {
    path: PathBuf,
    pub resume: bool,
}
impl Pending {
    pub fn save(
        id: Uuid,
        name: &str,
        input: &Value,
        manifest: Option<&str>,
        origin: &str,
    ) -> Result<Self> {
        let directory = super::credentials::state_directory("pending")?;
        let path = directory.join(format!("{id}.json"));
        let request = serde_json::to_vec(&(name, input, manifest, origin))?;
        let payload =
            serde_json::to_vec(&json!({"operation_id":id,"digest":hex::encode(digest(&request))}))?;
        let mut file = tempfile::NamedTempFile::new_in(&directory)?;
        file.write_all(&payload)?;
        file.as_file().sync_all()?;
        let resume = match file.persist_noclobber(&path) {
            Ok(_) => false,
            Err(err) if err.error.kind() == std::io::ErrorKind::AlreadyExists => {
                let metadata = fs::symlink_metadata(&path)?;
                if !metadata.is_file()
                    || metadata.len() != payload.len() as u64
                    || fs::read(&path)? != payload
                {
                    return Err(Error::conflict(
                        "operation_mismatch",
                        "An unresolved operation uses this ID with different input.",
                    ));
                }
                true
            }
            Err(err) => return Err(err.error.into()),
        };
        Ok(Self { path, resume })
    }
    pub fn complete(self) -> Result<()> {
        match fs::remove_file(self.path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other.map_err(Into::into),
        }
    }
}
