use crate::{Error, Result, contracts::input::File as Inline, digest};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use unicode_normalization::UnicodeNormalization;

pub const FILE_COUNT: usize = 256;
pub const FILE_LIMIT: usize = 10 * 1024 * 1024;
pub const PACKAGE_LIMIT: usize = 25 * 1024 * 1024;
pub const CHUNK_SIZE: usize = 48 * 1024;
pub const INLINE_LIMIT: usize = CHUNK_SIZE;
pub(super) const MAX_WARNINGS: usize = 32;

pub(super) fn too_large(message: &str) -> Error {
    Error::new(413, "package_too_large", message)
}

/// Canonical relative path shared by the publisher, the CLI and the content host.
/// The HTTP adapter supplies the path after exactly one strict URL decode.
pub fn validate_path(raw: &str) -> Result<String> {
    let path = raw.nfc().collect::<String>();
    if path.is_empty()
        || path.len() > 512
        || path.contains(['\\', ':', '?', '#', '%'])
        || path.chars().any(char::is_control)
    {
        return Err(Error::bad(
            "Use relative package paths of at most 512 bytes without URL delimiters, escapes or controls.",
        ));
    }
    for part in path.split('/') {
        let folded = part.to_ascii_lowercase();
        if part.is_empty()
            || part.starts_with('.')
            || part.trim() != part
            || part.ends_with('.')
            || matches!(
                folded.as_str(),
                "id_rsa"
                    | "id_ed25519"
                    | "credentials"
                    | "credentials.json"
                    | "service-account.json"
                    | "secrets.json"
                    | "auth.json"
                    | "token.json"
                    | "tokens.json"
                    | "service_account.json"
                    | "client_secret.json"
                    | "node_modules"
            )
            || folded.starts_with("client_secret_")
        {
            return Err(Error::bad(
                "Remove hidden files, credentials, dependency folders and empty, dot or padded path segments.",
            ));
        }
    }
    Ok(path)
}

/// Returns the canonical type included in the manifest. Client MIME values
/// never override this decision.
pub fn media_type(path: &str) -> Result<&'static str> {
    let ext = path
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default();
    Ok(match ext.as_str() {
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "json" => "application/json",
        "txt" => "text/plain",
        "csv" => "text/csv",
        "md" => "text/markdown",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "ico" => "image/x-icon",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "vtt" => "text/vtt",
        _ => {
            return Err(Error::bad(
                "Unsupported package file type. Check the static asset allowlist.",
            ));
        }
    })
}

pub(super) fn is_text(mime: &str) -> bool {
    mime.starts_with("text/") || matches!(mime, "application/json" | "image/svg+xml")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Entry {
    pub path: String,
    pub size: usize,
    pub sha256: String,
}

#[derive(Debug)]
pub(super) struct Manifest {
    pub entries: Vec<Entry>,
    pub hash: Vec<u8>,
    pub size: usize,
}

impl Manifest {
    pub fn checked(mut entries: Vec<Entry>) -> Result<Self> {
        if entries.is_empty() || entries.len() > FILE_COUNT {
            return Err(too_large("Choose between 1 and 256 files per package."));
        }
        let mut size = 0;
        let mut paths = BTreeSet::new();
        let mut encoded = Vec::from(&b"pages-manifest-v1\0"[..]);
        for entry in entries.iter_mut() {
            entry.path = validate_path(&entry.path)?;
            if paths.last().is_some_and(|p: &String| p >= &entry.path) {
                return Err(Error::bad(
                    "List unique normalized paths in ascending UTF-8 byte order.",
                ));
            }
            for (i, _) in entry.path.match_indices('/') {
                if paths.contains(&entry.path[..i]) {
                    return Err(Error::bad("A file cannot also be a directory."));
                }
            }
            paths.insert(entry.path.clone());
            if entry.size > FILE_LIMIT || size + entry.size > PACKAGE_LIMIT {
                return Err(too_large(
                    "Limit each file to 10 MiB and the full package to 25 MiB.",
                ));
            }
            size += entry.size;
            let mime = media_type(&entry.path)?;
            if entry.sha256.len() != 64
                || !entry
                    .sha256
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            {
                return Err(Error::bad(
                    "Each file needs a lowercase SHA-256 hex digest.",
                ));
            }
            for value in [entry.path.as_bytes(), mime.as_bytes()] {
                encoded.extend_from_slice(&(value.len() as u32).to_be_bytes());
                encoded.extend_from_slice(value);
            }
            encoded.extend_from_slice(&(entry.size as u64).to_be_bytes());
            encoded.extend(hex::decode(&entry.sha256).map_err(|_| Error::bad("Invalid digest."))?);
        }
        if !paths.contains("index.html") || size == 0 {
            return Err(Error::bad(
                "Include a UTF-8 index.html at the package root.",
            ));
        }
        Ok(Self {
            entries,
            hash: digest(&encoded),
            size,
        })
    }
}

pub(super) fn inline(files: Vec<Inline>) -> Result<(Manifest, Vec<u8>)> {
    if files.len() > FILE_COUNT {
        return Err(too_large("Choose at most 256 files per package."));
    }
    let mut sorted = BTreeMap::new();
    let mut total = 0;
    for file in files {
        let (path, bytes) = match file {
            Inline::Text { path, text } => (path, text.into_bytes()),
            Inline::Binary { path, data_base64 } => (path, decode(&data_base64)?),
        };
        total += bytes.len();
        if total > INLINE_LIMIT {
            return Err(too_large(
                "Inline files exceed 48 KiB. Use an upload instead.",
            ));
        }
        if sorted.insert(validate_path(&path)?, bytes).is_some() {
            return Err(Error::bad("A normalized file name occurs twice."));
        }
    }
    let mut entries = Vec::with_capacity(sorted.len());
    let mut data = Vec::with_capacity(total);
    for (path, contents) in sorted {
        entries.push(Entry {
            path,
            size: contents.len(),
            sha256: hex::encode(digest(&contents)),
        });
        data.extend(contents);
    }
    Ok((Manifest::checked(entries)?, data))
}

pub(super) fn decode(text: &str) -> Result<Vec<u8>> {
    if text.len() > CHUNK_SIZE.div_ceil(3) * 4 {
        return Err(too_large(
            "A base64 chunk can contain at most 48 KiB of bytes.",
        ));
    }
    STANDARD
        .decode(text)
        .map_err(|_| Error::bad("Invalid base64 data."))
}

pub(super) fn lint(path: &str, text: &str, warnings: &mut Vec<String>) {
    if warnings.len() >= MAX_WARNINGS {
        return;
    }
    let mut lower = text.to_ascii_lowercase();
    // SVG namespaces are identifiers, not requests for a remote resource.
    for namespace in ["http://www.w3.org/2000/svg", "http://www.w3.org/1999/xlink"] {
        if lower.contains(namespace) {
            lower = lower.replace(namespace, "");
        }
    }
    for (markers, message) in [
        (
            &[
                "https://",
                "http://",
                "src=\"//",
                "src='//",
                "href=\"//",
                "href='//",
            ][..],
            "Remote dependencies may be blocked. Include local assets and use relative URLs.",
        ),
        (
            &[
                "localstorage",
                "sessionstorage",
                "indexeddb",
                "document.cookie",
            ][..],
            "Browser storage is unavailable. Keep state in memory.",
        ),
        (
            &["<form"][..],
            "Network form submissions are blocked. Handle submit locally with preventDefault().",
        ),
        (
            &["window.open(", "target=\"_blank\"", "target='_blank'"][..],
            "Popups are blocked. Use in-page controls.",
        ),
        (
            &["alert(", "confirm(", "prompt("][..],
            "Native dialogs are blocked. Show messages inside the page.",
        ),
        (
            &[" download", ".download"][..],
            "Downloads are blocked. Display results inside the page.",
        ),
        (
            &["eval(", "new function("][..],
            "Dynamic code compilation is blocked. Use bundled scripts.",
        ),
    ] {
        if warnings.len() >= MAX_WARNINGS {
            break;
        }
        if markers.iter().any(|needle| lower.contains(needle)) {
            warnings.push(format!("{path} — {message}"));
        }
    }
}
