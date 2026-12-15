use super::client::Client;
use crate::{
    Error, Result, digest,
    publishing::{self, CHUNK_SIZE, FILE_COUNT, FILE_LIMIT, INLINE_LIMIT, PACKAGE_LIMIT},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{StreamExt, TryStreamExt, stream};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, io::Read, path::Path};
use uuid::Uuid;

/// Capture exactly the bytes checked and hashed. Limit traversal even when
/// there are deeply nested, empty or concurrently changing directories.
#[derive(Default)]
struct Walker {
    files: BTreeMap<String, Vec<u8>>,
    visited: usize,
    bytes: usize,
}

impl Walker {
    fn visit(&mut self, path: &Path, relative: &str, depth: usize) -> Result<()> {
        self.visited += 1;
        if self.visited > 4096 || depth > 64 {
            return Err(Error::bad(
                "The package directory tree is too large or too deep.",
            ));
        }
        let metadata = fs::symlink_metadata(path)?;
        if !metadata.is_file() && !metadata.is_dir() {
            return Err(Error::bad(
                "Publish regular files and directories only. Remove symlinks and special files.",
            ));
        }
        let mut options = fs::OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        let file = options.read(true).open(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let opened = file.metadata()?;
            if (metadata.dev(), metadata.ino()) != (opened.dev(), opened.ino()) {
                return Err(Error::bad("A package path changed during capture."));
            }
        }
        if metadata.is_dir() {
            // On Linux anchor child lookups to the open directory even after
            // an external rename. The descriptor lives until recursion returns.
            #[cfg(target_os = "linux")]
            let path = {
                use std::os::fd::AsRawFd;
                format!("/proc/self/fd/{}", file.as_raw_fd())
            };
            for entry in fs::read_dir(path)? {
                let entry = entry?;
                let name = entry
                    .file_name()
                    .into_string()
                    .map_err(|_| Error::bad("Package filenames must be UTF-8."))?;
                let next = if relative.is_empty() {
                    name
                } else {
                    format!("{relative}/{name}")
                };
                let normalized = publishing::validate_path(&next)?;
                self.visit(&entry.path(), &normalized, depth + 1)?;
            }
            return Ok(());
        }
        let name = if relative.is_empty() {
            let source = publishing::validate_path(
                path.file_name()
                    .and_then(|s| s.to_str())
                    .ok_or_else(|| Error::bad("Select an HTML document."))?,
            )?;
            if publishing::media_type(&source)? != "text/html" {
                return Err(Error::bad(
                    "Select one HTML document or a directory containing index.html.",
                ));
            }
            "index.html"
        } else {
            relative
        };
        let media = publishing::media_type(name)?;
        let remaining = FILE_LIMIT.min(PACKAGE_LIMIT.saturating_sub(self.bytes));
        if self.files.len() == FILE_COUNT || metadata.len() > remaining as u64 {
            return Err(Error::bad(
                "Use at most 256 files, 10 MiB per file and 25 MiB total.",
            ));
        }
        let mut data = Vec::with_capacity(metadata.len() as usize);
        file.take(remaining as u64 + 1).read_to_end(&mut data)?;
        if data.len() > remaining || data.len() as u64 != metadata.len() {
            return Err(Error::bad("A package file changed size during capture."));
        }
        if (media.starts_with("text/") || matches!(media, "image/svg+xml" | "application/json"))
            && std::str::from_utf8(&data).is_err()
        {
            return Err(Error::bad("Text files in a package must be UTF-8."));
        }
        self.bytes += data.len();
        if self.files.insert(name.to_owned(), data).is_some() {
            return Err(Error::bad("Two filenames have the same normalized path."));
        }
        Ok(())
    }
}

pub(super) struct Package {
    manifest: Value,
    files: BTreeMap<String, Vec<u8>>,
    pub hash: String,
    len: usize,
}

impl Package {
    pub fn read(path: &Path) -> Result<Self> {
        let mut walker = Walker::default();
        walker.visit(path, "", 0)?;
        let manifest=Value::Array(walker.files.iter()
            .map(|(path,bytes)|json!({"path":path,"size":bytes.len(),"sha256":hex::encode(digest(bytes))}))
            .collect());
        let hash = publishing::manifest_hash(&manifest)?;
        for (path, bytes) in &walker.files {
            eprintln!("  {path}  ({} bytes)", bytes.len())
        }
        eprintln!(
            "{} files, {} bytes. Check package contents for sensitive data.",
            walker.files.len(),
            walker.bytes
        );
        Ok(Self {
            files: walker.files,
            len: walker.bytes,
            manifest,
            hash,
        })
    }
    pub async fn attach(self, client: &Client, operation: Uuid, payload: &mut Value) -> Result<()> {
        if self.len <= INLINE_LIMIT {
            payload["files"] = Value::Array(
                self.files
                    .into_iter()
                    .map(|(path, bytes)| match std::str::from_utf8(&bytes) {
                        Ok(text) => json!({"path":path,"text":text}),
                        Err(_) => json!({"path":path,"data_base64":STANDARD.encode(bytes)}),
                    })
                    .collect(),
            );
            return Ok(());
        }
        let start_id = Uuid::new_v5(&operation, b"pages/start_upload");
        let seal_id = Uuid::new_v5(&operation, b"pages/seal_upload");
        let mut input = json!({"operation_id":start_id,"manifest":self.manifest});
        for (key, field) in [
            ("project_id", "project_id"),
            ("parent_id", "parent_id"),
            ("page_id", "target_page_id"),
        ] {
            if !payload[key].is_null() {
                input[field] = payload[key].clone()
            }
        }
        let reservation = client.call("start_upload", input).await?;
        let id: Uuid = crate::parse(&reservation["upload_id"])?;
        if reservation["chunk_size"] != CHUNK_SIZE {
            return Err(Error::bad("Unexpected upload chunk size."));
        }
        // Replaying a completed command reuses the original start and seal
        // receipts. A consumed handle is no longer readable as an active
        // upload. The final write still has to match its original input hash.
        let current = match client.call("get_upload", json!({"upload_id":id})).await {
            Ok(status) => Some(status),
            Err(e)
                if matches!(
                    e.code.as_str(),
                    "upload_consumed" | "upload_expired" | "not_found"
                ) =>
            {
                None
            }
            Err(e) => return Err(e),
        };
        if let Some(current) = current
            && current["sealed"] != true
        {
            let mut data = Vec::with_capacity(self.len);
            for bytes in self.files.into_values() {
                data.extend_from_slice(&bytes)
            }
            if client.brokered() {
                let received: Vec<usize> = crate::parse(&current["received_chunks"])?;
                let mut progress = 0;
                let requests=stream::iter(data.chunks(CHUNK_SIZE).enumerate()).map(|(index,part)|{
                    let received=&received;
                    async move{
                        if !received.contains(&index){
                            let input=json!({"upload_id":id,"index":index,"data_base64":STANDARD.encode(part)});
                            client.call("put_upload_chunk",input).await?;
                        }
                        Ok::<_,Error>(part.len())
                    }
                }).buffer_unordered(3);
                futures_util::pin_mut!(requests);
                while let Some(sent) = requests.try_next().await? {
                    progress += sent;
                    if progress == self.len || progress % (8 * CHUNK_SIZE) < CHUNK_SIZE {
                        eprintln!("Upload {progress}/{} bytes", self.len);
                    }
                }
            } else {
                eprintln!("Uploading {} bytes", self.len);
                client.upload(id, data).await?;
            }
        }
        let sealed = client
            .call(
                "seal_upload",
                json!({"operation_id":seal_id,"upload_id":id}),
            )
            .await?;
        if sealed["upload_id"] != reservation["upload_id"]
            || sealed["sealed"] != true
            || sealed["manifest_hash"] != self.hash
        {
            return Err(Error::conflict(
                "manifest_mismatch",
                "Server manifest does not match these local files.",
            ));
        }
        payload["upload_id"] = json!(id);
        Ok(())
    }
}
