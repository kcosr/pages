//! Frame tickets are capabilities for one immutable target. Every asset read
//! checks the originating authority live in one database snapshot first, then
//! serves immutable SHA-256-verified bytes from the bounded digest cache on a
//! hit or fetches them by primary key on a miss.
use crate::{Actor, App, Error, Result, auth, digest, parse, publishing, secret};
use axum::{
    body::{Body, Bytes},
    extract::Request,
    http::{HeaderMap, Method, StatusCode, header},
    response::Response,
};
use chrono::{DateTime, Utc};
use percent_encoding::percent_decode_str;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgConnection;
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
};
use uuid::Uuid;

const BLOB_CACHE_MAX_BYTES: usize = 64 * 1024 * 1024;
const BLOB_CACHE_MAX_ENTRY: usize = 4 * 1024 * 1024;
const BLOB_CACHE_MAX_ENTRIES: usize = 4096;

#[derive(Default)]
struct LruState {
    entries: HashMap<[u8; 32], (Bytes, u64)>,
    order: VecDeque<([u8; 32], u64)>,
    bytes: usize,
    generation: u64,
}

impl LruState {
    fn compact(&mut self) {
        if self.order.len() > self.entries.len().saturating_mul(4).saturating_add(64) {
            let Self { entries, order, .. } = self;
            order.retain(|(k, g)| entries.get(k).is_some_and(|(_, cur)| cur == g));
        }
    }
}

/// Bounded in-memory cache for immutable, SHA-256-keyed asset bytes.
/// Callers must authorize every request live in PostgreSQL before reading here.
pub struct BlobCache {
    max_bytes: usize,
    max_entry: usize,
    max_entries: usize,
    state: Mutex<LruState>,
    entry_count: AtomicUsize,
    hits: AtomicU64,
    misses: AtomicU64,
}

impl Default for BlobCache {
    fn default() -> Self {
        Self::with_limits(
            BLOB_CACHE_MAX_BYTES,
            BLOB_CACHE_MAX_ENTRY,
            BLOB_CACHE_MAX_ENTRIES,
        )
    }
}

impl BlobCache {
    pub fn with_limits(max_bytes: usize, max_entry: usize, max_entries: usize) -> Self {
        Self {
            max_bytes,
            max_entry,
            max_entries,
            state: Mutex::new(LruState::default()),
            entry_count: AtomicUsize::new(0),
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
        }
    }

    fn get(&self, digest: &[u8; 32]) -> Option<Bytes> {
        if self.entry_count.load(Ordering::Relaxed) == 0 {
            self.misses.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let next_gen = state.generation.wrapping_add(1);
        let found = if let Some((bytes, slot_gen)) = state.entries.get_mut(digest) {
            *slot_gen = next_gen;
            Some(bytes.clone())
        } else {
            None
        };
        if let Some(bytes) = found {
            state.generation = next_gen;
            state.order.push_back((*digest, next_gen));
            state.compact();
            self.hits.fetch_add(1, Ordering::Relaxed);
            Some(bytes)
        } else {
            self.misses.fetch_add(1, Ordering::Relaxed);
            None
        }
    }

    fn insert(&self, digest: [u8; 32], bytes: Bytes) {
        let len = bytes.len();
        if len > self.max_entry || len > self.max_bytes || self.max_entries == 0 {
            return;
        }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.entries.contains_key(&digest) {
            return;
        }
        while state.bytes.saturating_add(len) > self.max_bytes
            || state.entries.len() >= self.max_entries
        {
            let Some((old_key, old_gen)) = state.order.pop_front() else {
                break;
            };
            if state
                .entries
                .get(&old_key)
                .is_some_and(|(_, cur)| *cur == old_gen)
                && let Some((evicted, _)) = state.entries.remove(&old_key)
            {
                state.bytes = state.bytes.saturating_sub(evicted.len());
            }
        }
        let next_gen = state.generation.wrapping_add(1);
        state.generation = next_gen;
        state.bytes = state.bytes.saturating_add(len);
        state.entries.insert(digest, (bytes, next_gen));
        state.order.push_back((digest, next_gen));
        state.compact();
        self.entry_count
            .store(state.entries.len(), Ordering::Relaxed);
    }

    pub fn clear(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.entries.clear();
        state.order.clear();
        state.bytes = 0;
        self.entry_count.store(0, Ordering::Relaxed);
    }

    pub fn stats(&self) -> (u64, u64, usize, usize) {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        (
            self.hits.load(Ordering::Relaxed),
            self.misses.load(Ordering::Relaxed),
            state.bytes,
            state.entries.len(),
        )
    }
}

/// No caller-supplied identity enters the asset request. Session liveness,
/// current roles and grants, the exact link and its current recipients must
/// still authorize this particular target. The link branch walks the path
/// independently because a link need not grant a library role.
const AUTHORIZED: &str = r#"
WITH RECURSIVE candidate AS MATERIALIZED (
    SELECT v.secret_hash, v.page_id, v.revision_no, v.draft_id, v.history,
           v.session_id, v.link_id, v.link_restricted, c.user_id, i.title,
           i.parent_id, i.project_id, h.live_no, l.snapshot_no,
           coalesce(pub.submission_id,v.draft_id) AS target,
           CASE WHEN v.link_id IS NULL THEN item_role(c.user_id,i.project_id,i.id) END AS authority,
           least(statement_timestamp()+interval '15 minutes',l.expires_at,c.expires_at,
                 coalesce(c.last_used_at,c.issued_at)+interval '30 minutes') AS deadline
      FROM view_tickets v
      JOIN items i ON i.id=v.page_id
      JOIN page_heads h ON h.page_id=v.page_id
      JOIN projects p ON p.id=i.project_id
      JOIN principals owner ON owner.id=p.owner_id
      LEFT JOIN entra_users external_owner ON external_owner.user_id=p.owner_id
      LEFT JOIN publications pub ON (pub.page_id,pub.revision_no)=(v.page_id,v.revision_no)
      LEFT JOIN credentials c ON c.id=v.session_id
      LEFT JOIN users u ON u.id=c.user_id
      LEFT JOIN share_links l ON (l.id,l.page_id,l.restricted)=(v.link_id,v.page_id,v.link_restricted)
      CROSS JOIN site
     WHERE v.secret_hash=$1 AND v.expires_at>statement_timestamp()
       AND i.trash_id IS NULL AND p.suspended_at IS NULL
       AND ((p.shared AND site.multi_user) OR
            (NOT p.shared AND owner.disabled_at IS NULL AND external_owner.blocked_at IS NULL))
       AND (v.session_id IS NULL OR
            (c.kind='session' AND c.revoked_at IS NULL AND c.security_version=u.security_version
             AND c.expires_at>statement_timestamp()
             AND coalesce(c.last_used_at,c.issued_at)>statement_timestamp()-interval '30 minutes'))
       AND (v.link_id IS NULL OR
            (l.id IS NOT NULL AND l.revoked_at IS NULL
             AND (l.expires_at IS NULL OR l.expires_at>statement_timestamp())
             AND (l.snapshot_no IS NULL OR l.snapshot_no=v.revision_no)
             AND ((NOT l.restricted AND site.public_links AND v.session_id IS NULL)
                  OR (l.restricted AND site.multi_user AND v.session_id IS NOT NULL
                      AND EXISTS (SELECT 1 FROM link_recipients r
                                   JOIN effective_principals(c.user_id) allowed ON allowed.id=r.principal_id
                                  WHERE r.link_id=l.id)))))
), active_path(id,parent_id,project_id) AS (
    SELECT page_id,parent_id,project_id FROM candidate WHERE link_id IS NOT NULL
    UNION
    SELECT i.id,i.parent_id,i.project_id FROM items i JOIN active_path a
        ON (i.project_id,i.id)=(a.project_id,a.parent_id) WHERE i.trash_id IS NULL
), authorized AS MATERIALIZED (
    SELECT c.*,s.package_id
      FROM candidate c
      JOIN submissions s ON (s.id,s.page_id)=(c.target,c.page_id)
      JOIN credentials author ON author.id=s.submitted_by
     WHERE NOT EXISTS (SELECT 1 FROM withdrawals w WHERE w.package_id=s.package_id)
       AND CASE
        WHEN c.link_id IS NOT NULL THEN
          s.state='published' AND c.revision_no IS NOT NULL AND EXISTS (SELECT 1 FROM active_path WHERE parent_id IS NULL)
        WHEN c.draft_id IS NOT NULL THEN
          ((s.state='working' AND author.user_id=c.user_id AND c.authority>=2) OR
           (s.state='pending' AND (c.authority>=3 OR (c.authority>=2 AND author.user_id=c.user_id))))
        WHEN c.history THEN s.state='published' AND c.authority>=2
        ELSE s.state='published' AND c.authority>=1
       END
)
"#;

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Open {
    Page {
        page_id: Uuid,
        revision: Option<i64>,
    },
    Draft {
        submission_id: Uuid,
    },
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Redeem {
    secret: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Renew {
    ticket: String,
}

struct Target {
    page: Uuid,
    revision: Option<i64>,
    draft: Option<Uuid>,
    link: Option<Uuid>,
    restricted: Option<bool>,
    history: bool,
}

fn token_shape(raw: &str) -> bool {
    raw.len() == 43
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

async fn open_target(db: &mut PgConnection, request: Open) -> Result<Target> {
    let (page, revision, draft) = match request {
        Open::Page { page_id, revision } => (page_id, revision, None),
        Open::Draft { submission_id } => {
            let page = sqlx::query_scalar(
                "SELECT page_id FROM submissions WHERE id=$1 AND state IN ('working','pending')",
            )
            .bind(submission_id)
            .fetch_one(db)
            .await?;
            (page, None, Some(submission_id))
        }
    };
    Ok(Target {
        page,
        revision,
        draft,
        history: revision.is_some(),
        link: None,
        restricted: None,
    })
}

async fn redeem(db: &mut PgConnection, request: Redeem, logged_in: bool) -> Result<Target> {
    if !token_shape(&request.secret) {
        return Err(Error::missing());
    }
    let (id,page,revision,restricted):(Uuid,Uuid,Option<i64>,bool)=sqlx::query_as(
        "SELECT l.id,l.page_id,l.snapshot_no,l.restricted
         FROM share_links l JOIN items i ON i.id=l.page_id JOIN projects p ON p.id=i.project_id CROSS JOIN site
         WHERE l.secret_hash=$1 AND l.revoked_at IS NULL AND i.trash_id IS NULL AND p.suspended_at IS NULL
           AND (l.expires_at IS NULL OR l.expires_at>statement_timestamp())
           AND ((l.restricted AND site.multi_user) OR (NOT l.restricted AND site.public_links))")
        .bind(digest(request.secret.as_bytes())).fetch_one(db).await?;
    if restricted && !logged_in {
        return Err(Error::unauthorized());
    }
    Ok(Target {
        page,
        revision,
        draft: None,
        history: false,
        link: Some(id),
        restricted: Some(restricted),
    })
}

// Serialize a change to the head, proposal or link with issuance. Asset GETs
// use a single read snapshot and never take these locks or extend sessions.
async fn locked_live(db: &mut PgConnection, page: Uuid) -> Result<Option<i64>> {
    let project: Uuid = sqlx::query_scalar(
        "SELECT p.id FROM projects p JOIN items i ON p.id=i.project_id
        WHERE i.id=$1 AND p.suspended_at IS NULL FOR SHARE OF p",
    )
    .bind(page)
    .fetch_one(&mut *db)
    .await?;
    Ok(sqlx::query_scalar(
        "SELECT h.live_no FROM items i JOIN page_heads h ON i.id=h.page_id
            WHERE i.id=$1 AND i.project_id=$2 AND i.trash_id IS NULL FOR SHARE OF i,h",
    )
    .bind(page)
    .bind(project)
    .fetch_one(db)
    .await?)
}

async fn issue(db: &mut PgConnection, target: Target, session: Option<Uuid>) -> Result<String> {
    let live = locked_live(db, target.page).await?;
    let revision = if target.draft.is_none() {
        Some(target.revision.or(live).ok_or_else(Error::missing)?)
    } else {
        None
    };
    let session = if target.restricted == Some(false) {
        None
    } else {
        session
    };
    let ticket = secret();
    // The common admission query below runs before commit. A refusal rolls back
    // the provisional insert so a denied ticket can never become visible.
    let inserted=sqlx::query("INSERT INTO view_tickets(secret_hash,page_id,revision_no,draft_id,history,
             session_id,link_id,link_restricted,expires_at)
          SELECT $1,$2,$3,$4,$5,$6,$7,$8,statement_timestamp()+interval '15 minutes'
          WHERE ($3::bigint IS NULL OR EXISTS(SELECT 1 FROM publications WHERE page_id=$2 AND revision_no=$3))
            AND ($4::uuid IS NULL OR EXISTS(SELECT 1 FROM submissions WHERE page_id=$2 AND id=$4 AND state IN ('working','pending')))
            AND ($7::uuid IS NULL OR EXISTS(SELECT 1 FROM share_links WHERE id=$7 AND page_id=$2 AND revoked_at IS NULL))")
        .bind(digest(ticket.as_bytes())).bind(target.page).bind(revision).bind(target.draft)
        .bind(target.history).bind(session).bind(target.link).bind(target.restricted)
        .execute(db).await?.rows_affected();
    if inserted != 1 {
        return Err(Error::missing());
    }
    Ok(ticket)
}

/// Mint a session ticket, redeem a shared link or renew exactly the same
/// capability. The outer management router checks Origin and cookie CSRF.
pub async fn view(app: &App, actor: Option<&Actor>, op: &str, input: &Value) -> Result<Value> {
    let mut db = app.pool.begin().await?;
    sqlx::query("SELECT singleton FROM site FOR SHARE")
        .fetch_one(&mut *db)
        .await?;
    if let Some(actor) = actor {
        actor.require_session()?;
        sqlx::query("SELECT id FROM users WHERE id=$1 FOR SHARE")
            .bind(actor.user_id)
            .fetch_one(&mut *db)
            .await?;
        sqlx::query("SELECT id FROM credentials WHERE id=$1 FOR SHARE")
            .bind(actor.credential_id)
            .fetch_one(&mut *db)
            .await?;
        auth::recheck(&mut db, actor).await?;
    }
    let session = actor.map(|a| a.credential_id);
    let ticket = match op {
        "views" => {
            if session.is_none() {
                return Err(Error::unauthorized());
            }
            let target = open_target(&mut db, parse(input)?).await?;
            issue(&mut db, target, session).await?
        }
        "redeem" => {
            let target = redeem(&mut db, parse(input)?, session.is_some()).await?;
            issue(&mut db, target, session).await?
        }
        "renew" => {
            let r: Renew = parse(input)?;
            if !token_shape(&r.ticket) {
                return Err(Error::missing());
            }
            let page = sqlx::query_scalar(
                "SELECT page_id FROM view_tickets WHERE secret_hash=$1
                 AND (session_id IS NULL OR session_id=$2) AND expires_at>statement_timestamp()",
            )
            .bind(digest(r.ticket.as_bytes()))
            .bind(session)
            .fetch_one(&mut *db)
            .await?;
            locked_live(&mut db, page).await?;
            r.ticket
        }
        _ => return Err(Error::missing()),
    };
    let (page,revision,title,expires_at):(Uuid,Option<i64>,String,Option<DateTime<Utc>>)=sqlx::query_as(&format!(
        "{AUTHORIZED}, renewable AS (
         UPDATE view_tickets v SET expires_at=authorized.deadline FROM authorized
         WHERE v.secret_hash=authorized.secret_hash AND (authorized.session_id IS NULL OR authorized.session_id=$2)
           AND (authorized.draft_id IS NOT NULL OR authorized.history OR authorized.snapshot_no IS NOT NULL
                OR authorized.revision_no=authorized.live_no)
         RETURNING v.expires_at)
         SELECT page_id, revision_no, title, (SELECT expires_at FROM renewable)
         FROM authorized WHERE session_id IS NULL OR session_id=$2"))
        .bind(digest(ticket.as_bytes())).bind(session).fetch_one(&mut *db).await?;
    let expires_at = expires_at.ok_or_else(|| {
        Error::conflict(
            "revision_changed",
            "A new revision is available. Reload to view it.",
        )
    })?;
    db.commit().await?;
    Ok(
        json!({"ticket":ticket,"page_id":page,"revision":revision,"title":title,"expires_at":expires_at,
        "url":format!("{}/v/{ticket}/index.html",app.config.content_origin)}),
    )
}

fn split_path(raw: &str) -> Result<(&str, String)> {
    let (ticket, path) = raw
        .strip_prefix("/v/")
        .and_then(|path| path.split_once('/'))
        .ok_or_else(Error::missing)?;
    if !token_shape(ticket) || path.len() > 512 * 6 {
        return Err(Error::missing());
    }
    let bytes = path.as_bytes();
    for (i, c) in bytes.iter().enumerate() {
        if *c == b'%' {
            let pair = bytes.get(i + 1..i + 3).ok_or_else(Error::missing)?;
            if !pair.iter().all(u8::is_ascii_hexdigit)
                || pair.eq_ignore_ascii_case(b"2f")
                || pair.eq_ignore_ascii_case(b"5c")
            {
                return Err(Error::missing());
            }
        }
    }
    let decoded = percent_decode_str(path)
        .decode_utf8()
        .map_err(|_| Error::missing())?;
    Ok((
        ticket,
        publishing::validate_path(&decoded).map_err(|_| Error::missing())?,
    ))
}

fn policy(app: &App, ticket: &str) -> String {
    let content = format!("{}/v/{ticket}/", app.config.content_origin);
    let parent = &app.config.management_origin;
    format!(
        "sandbox allow-scripts allow-forms; default-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors {parent}; frame-src 'none'; object-src 'none'; worker-src 'none'; script-src 'unsafe-inline' {content}; style-src 'unsafe-inline' {content}; img-src data: {content}; media-src {content}; font-src {content}; connect-src {content}"
    )
}

// Internally use half-open byte offsets. A negative start denotes a suffix.
// Clamp large decimals above the maximum possible file size without overflow.
const AFTER_FILE: i32 = publishing::FILE_LIMIT as i32 + 1;
fn number(text: &str) -> Option<i32> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(
        text.bytes()
            .fold(0, |n, b| (n * 10 + i32::from(b - b'0')).min(AFTER_FILE)),
    )
}

fn range(v: &str) -> Option<(i32, i32)> {
    let (unit, raw) = v.split_once('=')?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    let (a, b) = raw.trim().split_once('-')?;
    if a.is_empty() {
        let suffix = number(b)?;
        return (suffix > 0).then_some((-suffix, AFTER_FILE));
    }
    let start = number(a)?;
    let end = if b.is_empty() {
        AFTER_FILE
    } else {
        number(b)? + 1
    };
    (end > start).then_some((start, end))
}

fn requested_range(headers: &HeaderMap) -> Option<(i32, i32)> {
    // Tickets have no ETag or modification date. If-Range cannot match.
    if headers.contains_key(header::IF_RANGE) {
        return None;
    }
    let mut values = headers.get_all(header::RANGE).iter();
    let first = values.next()?;
    let parsed = first.to_str().ok().and_then(range);
    // A malformed or multipart byte request is unsatisfiable. Defer the
    // response until we know this caller is entitled to see the file size.
    Some(parsed.filter(|_| values.next().is_none()).unwrap_or((0, 0)))
}

pub async fn respond(app: &App, req: Request) -> Result<Response> {
    let (parts, _) = req.into_parts();
    read_asset(
        app,
        parts.uri.path(),
        &parts.headers,
        parts.method == Method::HEAD,
    )
    .await
}

/// Authorize every asset request live in PostgreSQL first. After live
/// authorization resolves the immutable SHA-256 digest from `package_files`,
/// serve bytes from the bounded in-memory digest cache on a hit, or fetch the
/// verified blob by primary key on a miss.
async fn read_asset(
    app: &App,
    raw_path: &str,
    headers: &HeaderMap,
    head: bool,
) -> Result<Response> {
    let (ticket, path) = split_path(raw_path)?;
    let requested = requested_range(headers);
    let (start, end) = requested.unwrap_or((0, AFTER_FILE));
    let (mime, blob_digest): (String, Vec<u8>) = sqlx::query_as(&format!(
        "{AUTHORIZED}
         SELECT f.media_type, f.digest::bytea
         FROM authorized
         JOIN package_files f ON f.package_id=authorized.package_id
         WHERE f.path=$2"
    ))
    .bind(digest(ticket.as_bytes()))
    .bind(&path)
    .fetch_one(&app.pool)
    .await?;
    if publishing::media_type(&path)? != mime {
        return Err(Error::internal());
    }
    let digest_key: [u8; 32] = blob_digest.try_into().map_err(|_| Error::internal())?;
    let (total, lo, hi, bytes) = if let Some(cached) = app.blobs.get(&digest_key) {
        let total = i32::try_from(cached.len()).map_err(|_| Error::internal())?;
        let lo = if start < 0 {
            (total + start).max(0)
        } else {
            start
        };
        let hi = total.min(end);
        let slice = if head || hi <= lo {
            Bytes::new()
        } else if lo == 0 && hi == total {
            cached
        } else {
            cached.slice(lo as usize..hi as usize)
        };
        (total, lo, hi, slice)
    } else {
        let (total, lo, hi, raw): (i32, i32, i32, Vec<u8>) = sqlx::query_as(
            "WITH target AS (
                 SELECT bytes, octet_length(bytes) AS total FROM blobs WHERE digest=$1
             ), bounds AS (
                 SELECT *, CASE WHEN $2::int<0 THEN greatest(0,total+$2) ELSE $2 END AS lo,
                        least(total,$3::int) AS hi FROM target
             )
             SELECT total, lo, hi,
                    CASE WHEN $4 OR hi<=lo THEN ''::bytea
                         WHEN lo=0 AND hi=total THEN bytes
                         ELSE substring(bytes FROM lo+1 FOR hi-lo) END
             FROM bounds",
        )
        .bind(digest_key.as_slice())
        .bind(start)
        .bind(end)
        .bind(head)
        .fetch_one(&app.pool)
        .await?;
        let body = Bytes::from(raw);
        if !head && requested.is_none() && lo == 0 && hi == total {
            app.blobs.insert(digest_key, body.clone());
        }
        (total, lo, hi, body)
    };
    let mime = if mime.starts_with("text/")
        || matches!(mime.as_str(), "image/svg+xml" | "application/json")
    {
        format!("{mime}; charset=utf-8")
    } else {
        mime
    };
    let mut response = Response::builder()
        .header(header::ACCEPT_RANGES, "bytes")
        .header(
            header::ACCESS_CONTROL_EXPOSE_HEADERS,
            "Accept-Ranges, Content-Range",
        );
    if requested.is_some() {
        response = if hi <= lo {
            response
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_RANGE, format!("bytes */{total}"))
        } else {
            response.status(StatusCode::PARTIAL_CONTENT).header(
                header::CONTENT_RANGE,
                format!("bytes {lo}-{}/{total}", hi - 1),
            )
        };
    }
    response
        .header(header::CONTENT_TYPE, mime)
        .header(header::CONTENT_LENGTH, (hi - lo).max(0))
        .header(header::CONTENT_SECURITY_POLICY, policy(app, ticket))
        .header(header::REFERRER_POLICY, "no-referrer")
        .header(header::CACHE_CONTROL, "private, no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header("cross-origin-resource-policy", "cross-origin")
        .header(
            "permissions-policy",
            "camera=(), microphone=(), geolocation=(), payment=(), usb=(), display-capture=()",
        )
        .body(Body::from(bytes))
        .map_err(|_| Error::internal())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strict_paths_decode_once() {
        let ticket = secret();
        for bad in [
            "",
            "%2findex.html",
            "%5Cindex.html",
            "a/%2E%2e/file.txt",
            "a%252fb.txt",
            "img/%FF.png",
            "x%",
            "x%0",
            "x%20%",
            "index.html?raw",
            "/index.html",
            "x%00.html",
        ] {
            assert!(split_path(&format!("/v/{ticket}/{bad}")).is_err(), "{bad}");
        }
        assert_eq!(
            split_path(&format!("/v/{ticket}/img/e%CC%81%20cloud.png"))
                .unwrap()
                .1,
            "img/é cloud.png"
        );
    }

    #[test]
    fn blob_cache_enforces_byte_and_entry_bounds_with_lru_eviction() {
        let cache = BlobCache::with_limits(10, 6, 3);
        let k = |n: u8| [n; 32];
        // Oversized entry (> max_entry) is never cached.
        cache.insert(k(9), Bytes::from_static(b"1234567"));
        assert_eq!(cache.stats().2, 0);
        assert_eq!(cache.get(&k(9)), None);

        cache.insert(k(1), Bytes::from_static(b"aaaa")); // 4 bytes
        cache.insert(k(2), Bytes::from_static(b"bbbb")); // 8 bytes
        // Touch k(1) so k(2) becomes least recently used.
        assert_eq!(cache.get(&k(1)), Some(Bytes::from_static(b"aaaa")));
        // Inserting 4 more bytes (total would be 12 > 10) must evict k(2), keeping k(1).
        cache.insert(k(3), Bytes::from_static(b"cccc"));
        assert_eq!(cache.stats().2, 8);
        assert_eq!(cache.get(&k(2)), None);
        assert_eq!(cache.get(&k(1)), Some(Bytes::from_static(b"aaaa")));
        assert_eq!(cache.get(&k(3)), Some(Bytes::from_static(b"cccc")));
        let (hits, misses, bytes, entries) = cache.stats();
        assert_eq!((hits, misses, bytes, entries), (3, 2, 8, 2));

        // Repeated duplicate inserts do not grow LRU queue metadata.
        for _ in 0..1000 {
            cache.insert(k(1), Bytes::from_static(b"aaaa"));
        }
        assert!(cache.state.lock().unwrap().order.len() <= 64);

        // Entry-count limit evicts independently of the byte limit.
        let by_count = BlobCache::with_limits(1024, 1024, 2);
        by_count.insert(k(1), Bytes::from_static(b"a"));
        by_count.insert(k(2), Bytes::from_static(b"b"));
        assert_eq!(by_count.get(&k(1)), Some(Bytes::from_static(b"a")));
        by_count.insert(k(3), Bytes::from_static(b"c"));
        assert_eq!(by_count.stats().3, 2);
        assert_eq!(by_count.get(&k(2)), None);
        assert_eq!(by_count.get(&k(1)), Some(Bytes::from_static(b"a")));
        assert_eq!(by_count.get(&k(3)), Some(Bytes::from_static(b"c")));

        by_count.clear();
        assert_eq!((by_count.stats().2, by_count.stats().3), (0, 0));
    }
}
