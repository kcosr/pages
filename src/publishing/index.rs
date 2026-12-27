//! Inert, bounded article text. The tokenizer never creates a browsing context.
//! No JavaScript, external loads, layout or computed styles enter the index.
use crate::{Error, Result};
use html5ever::{
    LocalName,
    tokenizer::{
        BufferQueue, CharacterTokens, EndTag, Tag, TagToken, Token, TokenSink, TokenSinkResult,
        Tokenizer,
        states::{Rawtext, Rcdata, ScriptData},
    },
};
use sqlx::{Acquire, PgConnection, PgPool};
use std::cell::RefCell;
use unicode_casefold::UnicodeCaseFold;
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

const CAP: usize = 256 * 1024;

#[derive(Default)]
struct Text {
    body: String,
    elements: Vec<(LocalName, bool)>,
    space: bool,
    full: bool,
}

impl Text {
    fn push(&mut self, part: &str) {
        if self.elements.last().is_some_and(|(_, hidden)| *hidden) {
            return;
        }
        for c in part.chars() {
            if c.is_whitespace() || c.is_control() {
                self.space = !self.body.is_empty();
                continue;
            }
            if self.body.len() + c.len_utf8() + usize::from(self.space) > CAP {
                self.full = true;
                return;
            }
            if self.space {
                self.body.push(' ');
                self.space = false;
            }
            self.body.push(c);
        }
    }

    fn tag(&mut self, tag: Tag) -> TokenSinkResult<()> {
        let name: &str = &tag.name;
        let kind = match name {
            "script" => TokenSinkResult::RawData(ScriptData),
            "style" | "iframe" | "noscript" | "xmp" | "noembed" | "noframes" => {
                TokenSinkResult::RawData(Rawtext)
            }
            "textarea" | "title" => TokenSinkResult::RawData(Rcdata),
            _ => TokenSinkResult::Continue,
        };
        if !matches!(
            name,
            "a" | "b"
                | "em"
                | "i"
                | "strong"
                | "code"
                | "span"
                | "u"
                | "s"
                | "small"
                | "sub"
                | "sup"
                | "mark"
        ) {
            self.space = !self.body.is_empty();
        }
        if tag.kind == EndTag {
            if let Some(position) = self.elements.iter().rposition(|(n, _)| *n == tag.name) {
                self.elements.truncate(position);
            }
            return TokenSinkResult::Continue;
        }
        if matches!(
            name,
            "area"
                | "base"
                | "br"
                | "col"
                | "embed"
                | "hr"
                | "img"
                | "input"
                | "link"
                | "meta"
                | "param"
                | "source"
                | "track"
                | "wbr"
        ) {
            return TokenSinkResult::Continue;
        }
        // Bound malformed nesting without risking leaks from a dropped hidden container.
        if self.elements.len() >= 512 {
            self.full = true;
            return kind;
        }
        let hidden = self.elements.last().is_some_and(|(_, h)| *h)
            || matches!(
                name,
                "style"
                    | "script"
                    | "template"
                    | "iframe"
                    | "noscript"
                    | "nav"
                    | "noembed"
                    | "noframes"
            )
            || tag.attrs.iter().any(|a| match &*a.name.local {
                "hidden" => true,
                "aria-hidden" => a.value.eq_ignore_ascii_case("true"),
                "style" => {
                    let css = a
                        .value
                        .to_ascii_lowercase()
                        .replace(char::is_whitespace, "");
                    css.contains("display:none") || css.contains("visibility:hidden")
                }
                _ => false,
            });
        self.elements.push((tag.name, hidden));
        kind
    }
}

struct Collector<'a>(&'a RefCell<Text>);
impl TokenSink for Collector<'_> {
    type Handle = ();
    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let mut state = self.0.borrow_mut();
        if !state.full {
            match token {
                CharacterTokens(text) => state.push(&text),
                TagToken(tag) => return state.tag(tag),
                _ => {}
            }
        }
        TokenSinkResult::Continue
    }
}

pub(super) fn extract<'a>(html: impl IntoIterator<Item = &'a [u8]>) -> String {
    let mut data = RefCell::new(Text::default());
    for bytes in html {
        if data.get_mut().full {
            break;
        }
        let Ok(doc) = std::str::from_utf8(bytes) else {
            continue;
        };
        data.get_mut().elements.clear();
        data.get_mut().space = !data.get_mut().body.is_empty();
        let input = BufferQueue::default();
        input.push_back(doc.into());
        let parser = Tokenizer::new(Collector(&data), Default::default());
        let _ = parser.feed(&input);
        parser.end();
    }
    data.into_inner().body
}

pub(super) struct Projection {
    body: String,
    folded: String,
}

pub(super) fn project<'a>(html: impl IntoIterator<Item = &'a [u8]>) -> Projection {
    let body = extract(html);
    let folded = body.nfc().case_fold().nfc().collect();
    Projection { body, folded }
}

async fn clear_error(db: &mut PgConnection, page: Uuid) -> Result<()> {
    sqlx::query("DELETE FROM page_text_errors WHERE page_id=$1")
        .bind(page)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn remove_text(db: &mut PgConnection, page: Uuid) -> Result<()> {
    clear_error(db, page).await?;
    sqlx::query("DELETE FROM page_text WHERE page_id=$1")
        .bind(page)
        .execute(db)
        .await?;
    Ok(())
}

pub(super) async fn replace_text(
    db: &mut PgConnection,
    page: Uuid,
    version_no: i64,
    text: &Projection,
) -> Result<()> {
    clear_error(db, page).await?;
    sqlx::query(
        "INSERT INTO page_text(page_id,version_no,body,folded) VALUES($1,$2,$3,$4)
          ON CONFLICT(page_id) DO UPDATE SET version_no=EXCLUDED.version_no,body=EXCLUDED.body,folded=EXCLUDED.folded",
    )
    .bind(page)
    .bind(version_no)
    .bind(&text.body)
    .bind(&text.folded)
    .execute(db)
    .await?;
    Ok(())
}

const CURRENT: &str = "FROM items i JOIN page_heads h ON h.page_id=i.id
    JOIN publications p ON (p.page_id,p.version_no)=(i.id,h.active_version)
    JOIN submissions s ON s.id=p.submission_id
    CROSS JOIN site t
    WHERE i.trash_id IS NULL AND t.index_text AND NOT EXISTS
        (SELECT 1 FROM withdrawals w WHERE w.package_id=s.package_id)";

async fn body(db: &mut PgConnection, package: Uuid) -> Result<Projection> {
    let files:Vec<Vec<u8>>=sqlx::query_scalar("SELECT b.bytes FROM package_files f JOIN blobs b ON b.digest=f.digest
            WHERE f.package_id=$1 AND f.media_type='text/html' ORDER BY f.path='index.html' DESC,f.path COLLATE \"C\"")
        .bind(package).fetch_all(db).await?;
    tokio::task::spawn_blocking(move || project(files.iter().map(Vec::as_slice)))
        .await
        .map_err(|_| Error::internal())
}

// A failed page must not starve all later pages. Record only a coarse
// category and timing. Never persist untrusted text, snippets or SQL errors.
async fn record_error(
    db: &mut PgConnection,
    page: Uuid,
    version_no: i64,
    generation: i64,
    reason: &str,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO page_text_errors AS e(page_id,version_no,generation,attempts,last_attempt_at,retry_at,reason)
         VALUES($1,$2,$3,1,clock_timestamp(),clock_timestamp()+interval '1 minute',$4)
         ON CONFLICT(page_id) DO UPDATE SET
            version_no=$2,generation=$3,last_attempt_at=clock_timestamp(),reason=$4,
            attempts=CASE WHEN e.version_no=$2 AND e.generation=$3 THEN least(20,e.attempts+1) ELSE 1 END,
            retry_at=clock_timestamp()+interval '1 minute' *
               CASE WHEN e.version_no=$2 AND e.generation=$3 THEN least(60,1<<e.attempts) ELSE 1 END"
    ).bind(page).bind(version_no).bind(generation).bind(reason).execute(db).await?;
    tracing::warn!(reason, "page text indexing deferred");
    Ok(())
}

/// A scheduled pass yields immediately when another replica is indexing.
pub async fn backfill(pool: &PgPool, limit: i64) -> Result<u64> {
    Ok(batch(pool, limit).await?.unwrap_or_default())
}

/// The explicit admin command should drain the queue even if it meets an
/// active background worker. Wait without retaining a database connection.
pub async fn rebuild(pool: &PgPool) -> Result<()> {
    loop {
        match batch(pool, 32).await? {
            Some(0) => return Ok(()),
            Some(_) => tokio::task::yield_now().await,
            None => tokio::time::sleep(std::time::Duration::from_millis(200)).await,
        }
    }
}

// Hold a transaction-scoped advisory lock from selection through installation
// of *one* page. A cancellation, process failure or rollback releases the gate,
// including on pooled connections. Site, project and head locks are acquired
// only after extraction. Committing before the next file keeps them short.
async fn batch(pool: &PgPool, limit: i64) -> Result<Option<u64>> {
    let mut processed = 0;
    let mut cursor: Option<Uuid> = None;
    for _ in 0..limit.clamp(1, 250) {
        let mut tx = pool.begin().await?;
        let acquired: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(174468923, 2)")
            .fetch_one(&mut *tx)
            .await?;
        if !acquired {
            tx.rollback().await?;
            return Ok(None);
        }
        let entry:Option<(Uuid,Uuid,Uuid,i64,i64)>=sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT i.id,i.project_id,s.package_id,h.active_version,t.index_generation {CURRENT}
             AND ($1::uuid IS NULL OR i.id>$1)
             AND NOT EXISTS(SELECT 1 FROM page_text x WHERE (x.page_id,x.version_no)=(i.id,h.active_version))
             AND NOT EXISTS(SELECT 1 FROM page_text_errors e WHERE e.page_id=i.id AND e.version_no=h.active_version
                 AND e.generation=t.index_generation AND e.retry_at>statement_timestamp())
             ORDER BY i.id LIMIT 1"
        )))
        .bind(cursor)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((page, project, package, version_no, generation)) = entry else {
            tx.commit().await?;
            break;
        };
        cursor = Some(page);
        processed += 1;
        // Use savepoints so a statement failure can be recorded without
        // dropping the worker gate or committing a partial projection.
        let mut reading = tx.begin().await?;
        let text = match body(&mut reading, package).await {
            Ok(text) => {
                reading.commit().await?;
                Some(text)
            }
            Err(_) => {
                reading.rollback().await?;
                None
            }
        };
        let enabled: bool =
            sqlx::query_scalar("SELECT index_text AND index_generation=$1 FROM site FOR SHARE")
                .bind(generation)
                .fetch_one(&mut *tx)
                .await?;
        if !enabled {
            tx.rollback().await?;
            break;
        }
        sqlx::query("SELECT id FROM projects WHERE id=$1 FOR SHARE")
            .bind(project)
            .execute(&mut *tx)
            .await?;
        sqlx::query("SELECT page_id FROM page_heads WHERE page_id=$1 FOR UPDATE")
            .bind(page)
            .execute(&mut *tx)
            .await?;
        let ok: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT EXISTS (SELECT 1 {CURRENT}
             AND i.id=$1 AND i.project_id=$2 AND h.active_version=$3 AND s.package_id=$4)"
        )))
        .bind(page)
        .bind(project)
        .bind(version_no)
        .bind(package)
        .fetch_one(&mut *tx)
        .await?;
        if ok {
            if let Some(text) = text {
                let mut writing = tx.begin().await?;
                if replace_text(&mut writing, page, version_no, &text)
                    .await
                    .is_ok()
                {
                    writing.commit().await?;
                } else {
                    writing.rollback().await?;
                    record_error(&mut tx, page, version_no, generation, "write").await?;
                }
            } else {
                record_error(&mut tx, page, version_no, generation, "extraction").await?;
            }
        }
        tx.commit().await?;
    }
    Ok(Some(processed))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn article_text_ignores_active_and_hidden_content() {
        let one = r#"<title>Sky &amp; stars</title><script>if(a<b) secret()</script>
          <nav>site links</nav><h1>Or<em>io</em>n</h1><style>bad{}</style>
          <div hidden>hidden <b>nested</b></div><span aria-hidden="true">hidden</span>
          <template>inert</template><section style="display: none">nothing</section> Café"#;
        let two = "<nav>site links</nav><p>東京<broken";
        assert_eq!(
            extract([one.as_bytes(), two.as_bytes()]),
            "Sky & stars Orion Café 東京"
        );
    }
    #[test]
    fn indexing_truncates_at_a_utf8_boundary() {
        let big = "星".repeat(CAP);
        let body = extract([big.as_bytes()]);
        assert_eq!(body.len(), CAP / 3 * 3);
    }
}
