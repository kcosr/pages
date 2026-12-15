use super::{
    confirmation::Pagination,
    destination,
    navigation::{Source, listing},
};
use crate::{Actor, App, Error, Result, Role, title_key};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Scope {
    #[default]
    Library,
    Project,
    Folder,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Folder,
    Page,
    All,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Query {
    q: String,
    scope: Option<Scope>,
    project_id: Option<Uuid>,
    folder_id: Option<Uuid>,
    kind: Option<Kind>,
    include_text: Option<bool>,
    limit: Option<i64>,
    cursor: Option<String>,
}

pub(super) struct Terms<'a> {
    pub term: &'a str,
    pub folder: Option<Uuid>,
    pub project: Option<Uuid>,
    pub prefix: String,
    pub words: bool,
    pub substring: Option<String>,
    pub fuzzy: bool,
    pub body: bool,
    pub kind: Option<&'static str>,
}

fn patterns(term: &str) -> (String, Option<String>) {
    let escaped = term
        .replace('!', "!!")
        .replace('%', "!%")
        .replace('_', "!_");
    let prefix = format!("{escaped}%");
    // Patterns without a run of three letters or digits have no interior
    // trigram. A substring branch would force an unbounded index scan.
    let interior = term
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| word.chars().count() >= 3);
    let substring = interior.then(|| format!("%{prefix}"));
    (prefix, substring)
}

pub(super) async fn search(
    app: &App,
    db: &mut PgConnection,
    actor: &Actor,
    q: Query,
) -> Result<Value> {
    let term = title_key(&q.q)?;
    let scope = q.scope.unwrap_or_default();
    let project = match (scope, q.project_id, q.folder_id) {
        (Scope::Library, None, None) => None,
        (Scope::Project, Some(project), None) => {
            Some(destination(db, actor, Some(project), None, Role::Viewer).await?)
        }
        (Scope::Folder, project, Some(folder)) => {
            Some(destination(db, actor, project, Some(folder), Role::Viewer).await?)
        }
        _ => {
            return Err(Error::bad(
                "Choose a matching search scope and destination.",
            ));
        }
    };
    let kind = match q.kind {
        Some(Kind::Folder) => Some("folder"),
        Some(Kind::Page) => Some("page"),
        _ => None,
    };
    let body = q.include_text.unwrap_or(false);
    let paging = Pagination::new(
        app,
        actor,
        "search",
        json!([term, scope, project, q.folder_id, kind, body]),
        q.limit,
        q.cursor.as_deref(),
    )?;
    let (prefix, substring) = patterns(&term);
    let terms = Terms {
        term: &term,
        folder: q.folder_id,
        project,
        prefix,
        words: term.contains(' '),
        fuzzy: matches!(scope, Scope::Library) && term.chars().count() >= 4 && substring.is_some(),
        substring,
        body,
        kind,
    };
    // Plan with the actual prefix and enabled match branches, even after the
    // prepared statement has been used for several unrelated queries.
    sqlx::query("SET LOCAL plan_cache_mode=force_custom_plan")
        .execute(&mut *db)
        .await?;
    listing(db, actor, Source::Search(terms), paging).await
}

#[cfg(test)]
mod tests {
    use super::patterns;

    #[test]
    fn literal_and_short_queries() {
        assert_eq!(patterns("a_i%!!"), ("a!_i!%!!!!%".to_string(), None));
        assert_eq!(patterns("AI"), ("AI%".to_string(), None));
        assert_eq!(patterns("世界報").1.as_deref(), Some("%世界報%"));
    }
}
