//! Keep an operation identifier and a request fingerprint across a disconnect.
//! No title, file, credential, origin, package or receipt goes into this file.
use crate::{Error, Result, digest};
use serde_json::{Value, json};
use std::{env, fs, io::Write, path::PathBuf};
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
        broker: bool,
    ) -> Result<Self> {
        let root = env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|v| PathBuf::from(v).join(".local/state")))
            .filter(|p| p.is_absolute())
            .ok_or_else(|| Error::bad("Set an absolute XDG_STATE_HOME for operation recovery."))?;
        let directory = root.join("pages/pending");
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.recursive(true).create(&directory)?;
        let metadata = fs::symlink_metadata(&directory)?;
        if !metadata.is_dir() {
            return Err(Error::bad("Choose a private state directory."));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if metadata.permissions().mode() & 0o077 != 0 {
                return Err(Error::bad(
                    "Set the pending operation directory to mode 0700.",
                ));
            }
        }
        let path = directory.join(format!("{id}.json"));
        let request = serde_json::to_vec(&(name, input, manifest, broker))?;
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
