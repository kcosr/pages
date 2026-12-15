use super::{
    preparation::{Source, with_receipt},
    *,
};
use crate::contracts::input::{Create, File, Update};
use serde::Deserialize;
use serde_json::json;

pub(crate) const RETAINED_LIMIT: i64 = 2 * 1024 * 1024 * 1024;
const SUBMISSIONS_PER_MINUTE: i64 = 120;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EditorSave {
    operation_id: Uuid,
    page_id: Option<Uuid>,
    expected_active_version: Option<i64>,
    expected_activation: Option<i64>,
    project_id: Option<Uuid>,
    parent_id: Option<Uuid>,
    title: Option<String>,
    files: Option<Vec<File>>,
    upload_id: Option<Uuid>,
    message: Option<String>,
    replaces_submission_id: Option<Uuid>,
}

enum Target {
    New {
        project: Option<Uuid>,
        parent: Option<Uuid>,
        title: String,
    },
    Existing {
        page: Uuid,
        expected: Option<i64>,
        activation: Option<i64>,
    },
}

struct Submission {
    operation: Uuid,
    target: Target,
    message: String,
    upload: Option<Uuid>,
    working: bool,
    replaces: Option<Uuid>,
}

impl Submission {
    fn read(op: &str, input: &Value) -> Result<Self> {
        if input.get("files").is_some() == input.get("upload_id").is_some() {
            return Err(Error::bad("Choose exactly one package input."));
        }
        let request = match op {
            "create_page" => {
                let c: Create = parse(input)?;
                Self {
                    operation: c.operation_id,
                    target: Target::New {
                        project: c.project_id,
                        parent: c.parent_id,
                        title: c.title,
                    },
                    message: c.message.unwrap_or_default(),
                    upload: c.upload_id,
                    working: false,
                    replaces: None,
                }
            }
            "create_version" => {
                let u: Update = parse(input)?;
                if input.get("expected_active_version").is_none() {
                    return Err(Error::bad("Supply the expected active version."));
                }
                Self {
                    operation: u.operation_id,
                    target: Target::Existing {
                        page: u.page_id,
                        expected: parse(&input["expected_active_version"])?,
                        activation: None,
                    },
                    message: u.message.unwrap_or_default(),
                    upload: u.upload_id,
                    working: false,
                    replaces: None,
                }
            }
            "editor_save" => {
                let e: EditorSave = parse(input)?;
                if e.files.is_some() == e.upload_id.is_some() {
                    return Err(Error::bad("Choose exactly one package input."));
                }
                let target = if let Some(page) = e.page_id {
                    if input.get("expected_active_version").is_none()
                        || e.title.is_some()
                        || e.project_id.is_some()
                        || e.parent_id.is_some()
                    {
                        return Err(Error::bad(
                            "To edit an existing page, supply only its page ID and expected active version as the destination.",
                        ));
                    }
                    Target::Existing {
                        page,
                        expected: e.expected_active_version,
                        activation: e.expected_activation,
                    }
                } else {
                    if input.get("expected_active_version").is_some()
                        || e.expected_activation.is_some()
                        || e.replaces_submission_id.is_some()
                    {
                        return Err(Error::bad("A replacement requires an existing page."));
                    }
                    Target::New {
                        project: e.project_id,
                        parent: e.parent_id,
                        title: e.title.ok_or_else(|| Error::bad("Name the new page."))?,
                    }
                };
                Self {
                    operation: e.operation_id,
                    target,
                    message: e.message.unwrap_or_default(),
                    upload: e.upload_id,
                    working: true,
                    replaces: e.replaces_submission_id,
                }
            }
            _ => return Err(Error::missing()),
        };
        if request.message.chars().count() > 2000 || request.message.contains('\0') {
            return Err(Error::bad("Use a message of at most 2,000 characters."));
        }
        Ok(request)
    }
}

async fn check_rate(db: &mut PgConnection, user: Uuid) -> Result<()> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,32))")
        .bind(user.to_string())
        .execute(&mut *db)
        .await?;
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM submissions s JOIN credentials c ON c.id=s.submitted_by
        WHERE c.user_id=$1 AND s.submitted_at>clock_timestamp()-interval '1 minute'",
    )
    .bind(user)
    .fetch_one(db)
    .await?;
    if count >= SUBMISSIONS_PER_MINUTE {
        return Err(Error::new(
            429,
            "submission_rate",
            "This account reached 120 submissions per minute. Retry shortly.",
        ));
    }
    Ok(())
}

/// Check a new package or incoming subtree under the destination project lock.
pub async fn ensure_capacity(db: &mut PgConnection, project: Uuid, added_bytes: i64) -> Result<()> {
    if added_bytes < 0 {
        return Err(Error::internal());
    }
    // Charge logical package bytes. Deduplicated blob usage in a different
    // project cannot affect either quota or the observed error.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,33))")
        .bind(project.to_string())
        .execute(&mut *db)
        .await?;
    let retained: i64 = sqlx::query_scalar(
        "SELECT coalesce(sum(octet_length(b.bytes)),0)::bigint
        FROM items i JOIN packages p ON p.page_id=i.id JOIN package_files f ON f.package_id=p.id
        JOIN blobs b ON b.digest=f.digest WHERE i.project_id=$1",
    )
    .bind(project)
    .fetch_one(&mut *db)
    .await?;
    if retained.saturating_add(added_bytes) > RETAINED_LIMIT {
        return Err(Error::new(
            429,
            "project_quota",
            format!(
                "Adding {added_bytes} bytes would exceed the 2 GiB project limit. Ask the owner to free space."
            ),
        ));
    }
    Ok(())
}

async fn package_for(
    db: &mut PgConnection,
    project: Uuid,
    page: Uuid,
    prepared: &Prepared,
) -> Result<Uuid> {
    let existing:Option<(Uuid,bool)>=sqlx::query_as("SELECT p.id,w.package_id IS NOT NULL FROM packages p
        LEFT JOIN withdrawals w ON w.package_id=p.id WHERE p.page_id=$1 AND p.manifest_hash=$2 AND p.sealed")
        .bind(page).bind(&prepared.manifest.hash).fetch_optional(&mut *db).await?;
    if let Some((id, blocked)) = existing {
        return if blocked { Err(withdrawn()) } else { Ok(id) };
    }
    ensure_capacity(db, project, prepared.manifest.size as i64).await?;
    prepared.pin(db).await?;
    let package: Uuid = sqlx::query_scalar(
        "INSERT INTO packages(page_id,manifest_hash) VALUES($1,$2) RETURNING id",
    )
    .bind(page)
    .bind(&prepared.manifest.hash)
    .fetch_one(&mut *db)
    .await?;
    let entries = &prepared.manifest.entries;
    let paths = entries.iter().map(|e| e.path.as_str()).collect::<Vec<_>>();
    let types = entries
        .iter()
        .map(|e| media_type(&e.path))
        .collect::<Result<Vec<_>>>()?;
    let hashes = entries
        .iter()
        .map(|e| e.sha256.as_str())
        .collect::<Vec<_>>();
    sqlx::query("INSERT INTO package_files(package_id,path,media_type,digest)
       SELECT $1,src.path,src.mime,decode(src.hash,'hex') FROM unnest($2::text[],$3::text[],$4::text[]) AS src(path,mime,hash)")
       .bind(package).bind(paths).bind(types).bind(hashes).execute(&mut *db).await?;
    sqlx::query("UPDATE packages SET sealed=true WHERE id=$1")
        .bind(package)
        .execute(db)
        .await?;
    Ok(package)
}

pub(super) fn projection(prepared: &Prepared, enabled: bool) -> Result<Option<&index::Projection>> {
    if !enabled {
        return Ok(None);
    }
    prepared.body.as_ref().map(Some).ok_or_else(|| {
        Error::conflict(
            "index_changed",
            "Search indexing changed. Retry this operation.",
        )
    })
}

pub(super) async fn handle(
    app: &App,
    db: &mut PgConnection,
    actor: &Actor,
    op: &str,
    input: &Value,
    prepared: Option<Prepared>,
) -> Result<Value> {
    require_scope(actor, "submit")?;
    let request = Submission::read(op, input)?;
    if request.working {
        actor.require_session()?;
    }

    check_rate(db, actor.user_id).await?;
    let (project, page, base, parent, target) = match request.target {
        Target::New {
            project,
            parent,
            title,
        } => {
            let key = crate::title_key(&title)?;
            let project = destination(db, actor, project, parent, None, true).await?;
            let page: Uuid = sqlx::query_scalar(
                "INSERT INTO items(project_id,kind,listed,parent_id,title,title_key,created_by)
                 VALUES($1,'page',false,$2,$3,$4,$5) RETURNING id",
            )
            .bind(project)
            .bind(parent)
            .bind(title.trim())
            .bind(key)
            .bind(actor.user_id)
            .fetch_one(&mut *db)
            .await?;
            sqlx::query("INSERT INTO page_heads(page_id) VALUES($1)")
                .bind(page)
                .execute(&mut *db)
                .await?;
            (project, page, None, parent, None)
        }
        Target::Existing {
            page,
            expected,
            activation,
        } => {
            let project = destination(db, actor, None, None, Some(page), false).await?;
            let current = lock_page(db, project, page).await?;
            check_base(current, expected)?;
            if let Some(counter) = activation
                && counter != activation_no(db, page).await?
            {
                return Err(Error::conflict(
                    "active_version_conflict",
                    "The active version changed. Reload your draft and choose which changes to keep.",
                ));
            }
            (project, page, current, None, Some(page))
        }
    };
    if let Some(replaces) = request.replaces {
        activation::close_working(db, actor, page, replaces).await?;
    }
    if let Some(upload) = request.upload {
        uploads::verify(
            db,
            actor,
            upload,
            project,
            parent,
            target,
            prepared.as_ref(),
        )
        .await?;
    }
    let prepared = prepared.ok_or_else(|| {
        Error::conflict(
            "package_changed",
            "Package state changed. Check the target and retry.",
        )
    })?;
    if prepared.source != request.upload.map(Source::Upload).unwrap_or(Source::Inline) {
        return Err(stale());
    }
    let package = package_for(db, project, page, &prepared).await?;
    let number = if request.working {
        None
    } else {
        Some(next_version(db, page).await?)
    };
    let submission:Uuid=sqlx::query_scalar(
        "INSERT INTO submissions(page_id,package_id,base_version,base_activation,submitted_by,message,version_no,state,replaces_submission_id)
          SELECT page_id,$2,$3,activation_no,$4,$5,$6,$7::text::version_state,$8
          FROM page_heads WHERE page_id=$1 RETURNING id")
        .bind(page).bind(package).bind(base).bind(actor.credential_id).bind(request.message)
        .bind(number).bind(if request.working {"working"} else {"saved"}).bind(request.replaces)
        .fetch_one(&mut *db).await?;
    if let Some(upload) = request.upload {
        uploads::consume(db, upload, submission).await?;
    }
    let mut saved = read::draft(db, actor, submission).await?.json(app, actor);
    if let Some(upload) = request.upload {
        saved["upload_id"] = json!(upload);
    }
    Ok(with_receipt(saved, request.operation, &prepared.warnings))
}

// The caller inserted this page or locked its head. Never derive the next
// number from the active pointer, which can move backwards or be empty.
pub(super) async fn next_version(db: &mut PgConnection, page: Uuid) -> Result<i64> {
    Ok(
        sqlx::query_scalar(
            "SELECT coalesce(max(version_no),0)+1 FROM submissions WHERE page_id=$1",
        )
        .bind(page)
        .fetch_one(db)
        .await?,
    )
}
async fn activation_no(db: &mut PgConnection, page: Uuid) -> Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT activation_no FROM page_heads WHERE page_id=$1")
            .bind(page)
            .fetch_one(db)
            .await?,
    )
}
