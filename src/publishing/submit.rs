use super::{
    preparation::{Source, with_receipt},
    *,
};
use crate::contracts::input::{Create, File, Restore, Update};
use serde::Deserialize;

pub(crate) const RETAINED_LIMIT: i64 = 2 * 1024 * 1024 * 1024;
const SUBMISSIONS_PER_MINUTE: i64 = 120;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EditorSave {
    operation_id: Uuid,
    page_id: Option<Uuid>,
    expected_revision: Option<i64>,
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
        restore: Option<i64>,
    },
}

struct Submission {
    operation: Uuid,
    target: Target,
    message: String,
    draft_only: bool,
    upload: Option<Uuid>,
    working: bool,
    replaces: Option<Uuid>,
}

impl Submission {
    fn read(op: &str, input: &Value) -> Result<Self> {
        if op != "restore_revision"
            && (input.get("files").is_some() == input.get("upload_id").is_some())
        {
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
                    draft_only: c.draft_only.unwrap_or(false),
                    upload: c.upload_id,
                    working: false,
                    replaces: None,
                }
            }
            "update_page" => {
                let u: Update = parse(input)?;
                if input.get("expected_revision").is_none() {
                    return Err(Error::bad("Supply the expected live revision."));
                }
                Self {
                    operation: u.operation_id,
                    target: Target::Existing {
                        page: u.page_id,
                        expected: parse(&input["expected_revision"])?,
                        restore: None,
                    },
                    message: u.message.unwrap_or_default(),
                    draft_only: u.draft_only.unwrap_or(false),
                    upload: u.upload_id,
                    working: false,
                    replaces: None,
                }
            }
            "restore_revision" => {
                let r: Restore = parse(input)?;
                Self {
                    operation: r.operation_id,
                    target: Target::Existing {
                        page: r.page_id,
                        expected: Some(parse(&input["expected_revision"])?),
                        restore: Some(parse(&input["revision"])?),
                    },
                    message: r.message.unwrap_or_default(),
                    draft_only: r.draft_only.unwrap_or(false),
                    upload: None,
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
                    if input.get("expected_revision").is_none()
                        || e.title.is_some()
                        || e.project_id.is_some()
                        || e.parent_id.is_some()
                    {
                        return Err(Error::bad(
                            "To edit an existing page, supply only its page ID and expected revision as the destination.",
                        ));
                    }
                    Target::Existing {
                        page,
                        expected: e.expected_revision,
                        restore: None,
                    }
                } else {
                    if input.get("expected_revision").is_some()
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
                    draft_only: true,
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

#[derive(sqlx::FromRow)]
struct Settings {
    review_new: bool,
    review_updates: bool,
    policy_version: i64,
    index_text: bool,
}

#[derive(Clone, Copy)]
enum SubmissionKind {
    Create,
    FirstPending,
    Update,
    ReplaceWithdrawn,
    Working,
}

impl Settings {
    fn reason(
        &self,
        kind: SubmissionKind,
        actor: &Actor,
        role: Role,
        shared: bool,
        draft_only: bool,
    ) -> Option<&'static str> {
        match kind {
            SubmissionKind::Working => Some("editor"),
            SubmissionKind::FirstPending => Some("first_pending"),
            SubmissionKind::ReplaceWithdrawn => Some("policy"),
            _ if draft_only || actor.session => Some("requested"),
            SubmissionKind::Create if self.review_new => Some("policy"),
            SubmissionKind::Update if self.review_updates => Some("policy"),
            _ if role < Role::Manager
                || !actor.has("publish")
                || (shared && !actor.has("publish_shared")) =>
            {
                Some("scope")
            }
            _ => None,
        }
    }
}

pub(super) async fn shared_audience(
    db: &mut PgConnection,
    owner: Uuid,
    page: Uuid,
) -> Result<bool> {
    Ok(sqlx::query_scalar("WITH RECURSIVE path AS (
         SELECT id,parent_id FROM items WHERE id=$1 UNION SELECT i.id,i.parent_id FROM items i JOIN path ON path.parent_id=i.id)
         SELECT p.shared OR p.owner_id<>$2 OR EXISTS (
             SELECT 1 FROM item_grants g JOIN path ON g.item_id=path.id WHERE g.principal_id<>$2)
             OR EXISTS(SELECT 1 FROM share_links WHERE page_id=$1 AND snapshot_no IS NULL
                 AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at>statement_timestamp()))
         FROM projects p JOIN items i ON p.id=i.project_id WHERE i.id=$1")
        .bind(page).bind(owner).fetch_one(db).await?)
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

pub(super) async fn publish_locked(
    db: &mut PgConnection,
    actor: &Actor,
    page: Uuid,
    base: Option<i64>,
    submission: Uuid,
    text: Option<&index::Projection>,
) -> Result<()> {
    let next = base.unwrap_or(0) + 1;
    sqlx::query("INSERT INTO publications(page_id,revision_no,submission_id) VALUES($1,$2,$3)")
        .bind(page)
        .bind(next)
        .bind(submission)
        .execute(&mut *db)
        .await?;
    let updated = sqlx::query(
        "UPDATE page_heads SET live_no=$2 WHERE page_id=$1 AND live_no IS NOT DISTINCT FROM $3",
    )
    .bind(page)
    .bind(next)
    .bind(base)
    .execute(&mut *db)
    .await?
    .rows_affected();
    if updated != 1 {
        return Err(stale());
    }
    let project: Uuid = sqlx::query_scalar(
        "UPDATE items SET listed=true,version=version+1,changed_at=clock_timestamp()
        WHERE id=$1 AND trash_id IS NULL RETURNING project_id",
    )
    .bind(page)
    .fetch_one(&mut *db)
    .await?;
    if base.is_none() {
        sqlx::query("UPDATE projects SET tree_version=tree_version+1 WHERE id=$1")
            .bind(project)
            .execute(&mut *db)
            .await?;
    }
    sqlx::query(
        "UPDATE submissions SET state='superseded',decided_by=$2,decided_at=clock_timestamp()
         WHERE page_id=$1 AND state='pending' AND base_no IS NOT DISTINCT FROM $3",
    )
    .bind(page)
    .bind(actor.credential_id)
    .bind(base)
    .execute(&mut *db)
    .await?;
    sqlx::query(
        "DELETE FROM view_tickets WHERE page_id=$1 AND draft_id IS NOT NULL
          AND draft_id IN (SELECT id FROM submissions WHERE page_id=$1 AND state<>'working')",
    )
    .bind(page)
    .execute(&mut *db)
    .await?;
    if let Some(text) = text {
        index::replace_text(db, page, next, text).await?;
    } else {
        remove_text(db, page).await?;
    }
    Ok(())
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
    let settings: Settings =
        sqlx::query_as("SELECT review_new,review_updates,policy_version,index_text FROM site")
            .fetch_one(&mut *db)
            .await?;
    check_rate(db, actor.user_id).await?;
    let (project, page, base, restore, kind, parent, target, role) = match request.target {
        Target::New {
            project,
            parent,
            title,
        } => {
            let key = crate::title_key(&title)?;
            let project = destination(db, actor, project, parent, None, true).await?;
            let role = required_role(db, actor, project, parent, Role::Contributor).await?;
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
            (
                project,
                page,
                None,
                None,
                SubmissionKind::Create,
                parent,
                None,
                role,
            )
        }
        Target::Existing {
            page,
            expected,
            restore,
        } => {
            let project = destination(db, actor, None, None, Some(page), false).await?;
            let role = required_role(db, actor, project, Some(page), Role::Contributor).await?;
            let current = lock_page(db, project, page).await?;
            check_base(current, expected)?;
            let kind = if current.is_none() {
                SubmissionKind::FirstPending
            } else if read::publication(db, page, current.unwrap_or_default())
                .await?
                .1
            {
                SubmissionKind::ReplaceWithdrawn
            } else {
                SubmissionKind::Update
            };
            if restore.is_some() {
                require_scope(actor, "source")?;
                if role < Role::Manager {
                    return Err(Error::forbidden());
                }
            }
            (
                project,
                page,
                current,
                restore,
                kind,
                None,
                Some(page),
                role,
            )
        }
    };
    if let Some(replaces) = request.replaces {
        decisions::close_own(db, actor, page, base, replaces, true).await?;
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
    let stored = if let Some(number) = restore {
        let (package, blocked) = read::publication(db, page, number).await?;
        if blocked {
            return Err(withdrawn());
        }
        Some(package)
    } else {
        None
    };
    let prepared = prepared.ok_or_else(|| {
        Error::conflict(
            "package_changed",
            "Package state changed. Check the target and retry.",
        )
    })?;
    let expected_source = stored
        .map(Source::Stored)
        .or_else(|| request.upload.map(Source::Upload))
        .unwrap_or(Source::Inline);
    if prepared.source != expected_source {
        return Err(stale());
    }
    let package = if let Some(stored) = stored {
        stored
    } else {
        package_for(db, project, page, &prepared).await?
    };
    let shared = shared_audience(db, actor.user_id, page).await?;
    let reason = settings.reason(
        if request.working {
            SubmissionKind::Working
        } else {
            kind
        },
        actor,
        role,
        shared,
        request.draft_only,
    );
    let state = if request.working {
        "working"
    } else if reason.is_some() {
        "pending"
    } else {
        "published"
    };
    let submission:Uuid=sqlx::query_scalar("INSERT INTO submissions(page_id,package_id,base_no,restore_no,submitted_by,message,
                policy_version,review_reason,state,decided_by,decided_at,replaces_submission_id)
            VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9::text::decision,
               CASE WHEN $8::text IS NULL THEN $5::uuid END, CASE WHEN $8::text IS NULL THEN clock_timestamp() END,$10) RETURNING id")
        .bind(page).bind(package).bind(base).bind(restore).bind(actor.credential_id).bind(request.message)
        .bind(settings.policy_version).bind(reason).bind(state).bind(request.replaces)
        .fetch_one(&mut *db).await?;
    if let Some(upload) = request.upload {
        uploads::consume(db, upload, submission).await?;
    }
    if reason.is_none() {
        publish_locked(
            db,
            actor,
            page,
            base,
            submission,
            projection(&prepared, settings.index_text)?,
        )
        .await?;
    }
    let saved = read::draft(db, actor, submission).await?;
    Ok(with_receipt(
        saved.json(app, actor),
        request.operation,
        &prepared.warnings,
    ))
}
