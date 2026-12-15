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
use sqlx::{PgConnection, PgPool};
use std::cell::RefCell;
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

pub async fn remove_text(db: &mut PgConnection, page: Uuid) -> Result<()> {
    sqlx::query("DELETE FROM page_text WHERE page_id=$1")
        .bind(page)
        .execute(db)
        .await?;
    Ok(())
}

pub(super) async fn replace_text(
    db: &mut PgConnection,
    page: Uuid,
    revision: i64,
    body: &str,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO page_text(page_id,revision_no,body) VALUES($1,$2,$3)
          ON CONFLICT(page_id) DO UPDATE SET revision_no=EXCLUDED.revision_no,body=EXCLUDED.body",
    )
    .bind(page)
    .bind(revision)
    .bind(body)
    .execute(db)
    .await?;
    Ok(())
}

const CURRENT: &str = "FROM items i JOIN page_heads h ON h.page_id=i.id
    JOIN publications p ON (p.page_id,p.revision_no)=(i.id,h.live_no)
    JOIN submissions s ON s.id=p.submission_id
    CROSS JOIN site t
    WHERE i.trash_id IS NULL AND t.index_text AND NOT EXISTS
        (SELECT 1 FROM withdrawals w WHERE w.package_id=s.package_id)";

async fn body(db: &mut PgConnection, package: Uuid) -> Result<String> {
    let files:Vec<Vec<u8>>=sqlx::query_scalar("SELECT b.bytes FROM package_files f JOIN blobs b ON b.digest=f.digest
            WHERE f.package_id=$1 AND f.media_type='text/html' ORDER BY f.path='index.html' DESC,f.path COLLATE \"C\"")
        .bind(package).fetch_all(db).await?;
    tokio::task::spawn_blocking(move || extract(files.iter().map(Vec::as_slice)))
        .await
        .map_err(|_| Error::internal())
}

/// Called under the project lock when a page is restored from Trash.
pub async fn refresh_index(db: &mut PgConnection, page: Uuid) -> Result<()> {
    let current: Option<(i64, Uuid)> = sqlx::query_as(&format!(
        "SELECT h.live_no,s.package_id {CURRENT} AND i.id=$1"
    ))
    .bind(page)
    .fetch_optional(&mut *db)
    .await?;
    if let Some((revision, package)) = current {
        let text = body(db, package).await?;
        replace_text(db, page, revision, &text).await
    } else {
        remove_text(db, page).await
    }
}

/// Process a bounded batch. Extraction occurs outside the write locks. Confirm
/// both the generation and the exact publication again before installing text.
pub async fn backfill(pool: &PgPool, limit: i64) -> Result<u64> {
    let rows: Vec<(Uuid, Uuid, Uuid, i64, i64)> = sqlx::query_as(&format!(
        "SELECT i.id,i.project_id,s.package_id,h.live_no,t.index_generation {CURRENT}
         AND NOT EXISTS(SELECT 1 FROM page_text x WHERE (x.page_id,x.revision_no)=(i.id,h.live_no))
         ORDER BY i.id LIMIT $1"
    ))
    .bind(limit.clamp(1, 250))
    .fetch_all(pool)
    .await?;
    for &(page, project, package, revision, generation) in &rows {
        let text = body(&mut *pool.acquire().await?, package).await?;
        let mut tx = pool.begin().await?;
        let enabled: bool =
            sqlx::query_scalar("SELECT index_text AND index_generation=$1 FROM site FOR SHARE")
                .bind(generation)
                .fetch_one(&mut *tx)
                .await?;
        if !enabled {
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
        let ok: bool = sqlx::query_scalar(&format!(
            "SELECT EXISTS (SELECT 1 {CURRENT}
             AND i.id=$1 AND i.project_id=$2 AND h.live_no=$3 AND s.package_id=$4)"
        ))
        .bind(page)
        .bind(project)
        .bind(revision)
        .bind(package)
        .fetch_one(&mut *tx)
        .await?;
        if ok {
            replace_text(&mut tx, page, revision, &text).await?;
        }
        tx.commit().await?;
    }
    Ok(rows.len() as u64)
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
