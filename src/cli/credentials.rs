//! Keep CLI credentials private and serialize refreshes from separate processes.
use super::client::valid_token;
use crate::{Error, Result, digest};
use serde::{Deserialize, Serialize};
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Grant {
    pub resource: String,
    pub scope: String,
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: i64,
    pub refreshing: bool,
}

pub(super) fn state_directory(name: &str) -> Result<PathBuf> {
    let state = env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|v| PathBuf::from(v).join(".local/state")))
        .filter(|p| p.is_absolute())
        .ok_or_else(|| Error::bad("Set an absolute XDG_STATE_HOME for Pages CLI state."))?;
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    let pages = state.join("pages");
    let directory = pages.join(name);
    for path in [&pages, &directory] {
        builder.recursive(true).create(path)?;
        let meta = fs::symlink_metadata(path)?;
        if !meta.is_dir() {
            return Err(Error::bad(
                "Use a private Pages state directory without symlinks.",
            ));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let mask = if path == &directory { 0o077 } else { 0o022 };
            // SAFETY: geteuid has no arguments or preconditions.
            if meta.uid() != unsafe { libc::geteuid() } || meta.mode() & mask != 0 {
                return Err(Error::bad(
                    "Restrict the Pages state directory to the owner (chmod 700).",
                ));
            }
        }
    }
    Ok(directory)
}

fn open_private(path: &Path, lock: bool) -> Result<Option<File>> {
    let mut opts = OpenOptions::new();
    opts.read(true).write(lock).create(lock);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .mode(0o600);
    }
    let file = match opts.open(path) {
        Ok(file) => file,
        Err(e) if !lock && e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => {
            return Err(Error::bad(
                "Cannot open the private CLI credential file. Check its permissions and remove symlinks.",
            ));
        }
    };
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > 64 * 1024 {
        return Err(Error::bad("Expected a regular CLI credential file."));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: geteuid has no arguments or preconditions.
        if meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 || meta.nlink() != 1
        {
            return Err(Error::bad(
                "Restrict the CLI credential file to the owner (chmod 600) and remove any hard links.",
            ));
        }
    }
    Ok(Some(file))
}

pub(super) struct Store {
    // This file stays in place when a rotated grant atomically replaces the JSON file.
    _lock: File,
    path: PathBuf,
}

impl Store {
    pub async fn lock(origin: &str) -> Result<Self> {
        let key = hex::encode(digest(origin.as_bytes()));
        tokio::task::spawn_blocking(move || {
            let dir = state_directory("oauth")?;
            let path = dir.join(format!("{key}.json"));
            let file = open_private(&dir.join(format!("{key}.lock")), true)?
                .ok_or_else(Error::internal)?;
            file.lock()?;
            Ok(Self { _lock: file, path })
        })
        .await
        .map_err(|_| Error::internal())?
    }

    pub fn read(&self, resource: &str) -> Result<Option<Grant>> {
        let Some(file) = open_private(&self.path, false)? else {
            return Ok(None);
        };
        let invalid = || {
            Error::bad(
                "Invalid saved CLI credentials. Revoke this connection in Pages and remove its local credential file.",
            )
        };
        let mut bytes = Vec::new();
        file.take(65537).read_to_end(&mut bytes)?;
        let grant: Grant = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        if grant.resource != resource
            || !valid_token(&grant.access_token)
            || !valid_token(&grant.refresh_token)
        {
            return Err(invalid());
        }
        Ok(Some(grant))
    }

    pub fn replace(&self, grant: &Grant) -> Result<()> {
        let dir = self.path.parent().ok_or_else(Error::internal)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        temp.write_all(&serde_json::to_vec(grant)?)?;
        temp.as_file().sync_all()?;
        temp.persist(&self.path).map_err(|e| e.error)?;
        #[cfg(unix)]
        File::open(dir)?.sync_all()?;
        Ok(())
    }

    pub fn remove(&self) -> Result<()> {
        fs::remove_file(&self.path)?;
        #[cfg(unix)]
        File::open(self.path.parent().ok_or_else(Error::internal)?)?.sync_all()?;
        Ok(())
    }
}
