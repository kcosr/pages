use super::{
    preparation::{Source, with_receipt},
    read::Draft,
    *,
};
use crate::{digest, library::confirmation};
use serde::Deserialize;
use serde_json::json;
use sqlx::Row;

// A sibling can be created, shared or published during a review. Bind only
// the destination, grants, live links and policy relevant to this release.
// Hash identifiers so an item-only reviewer cannot learn hidden ancestors,
// individual group or link recipients, or project identifiers.
async fn review_context(
    db: &mut PgConnection,
    actor: &Actor,
    draft: &Draft,
) -> Result<(Value, Value, bool)> {
    let context = sqlx::query(
        "WITH RECURSIVE path AS (
            SELECT id,parent_id,title FROM items WHERE id=$1
            UNION SELECT i.id,i.parent_id,i.title FROM items i JOIN path ON path.parent_id=i.id
         ), grants AS (
            SELECT principal_id,role FROM project_members WHERE project_id=$2
            UNION SELECT principal_id,role FROM item_grants g JOIN path ON g.item_id=path.id
         ), links AS (
            SELECT l.id,l.restricted,l.expires_at FROM share_links l
            WHERE page_id=$1 AND snapshot_no IS NULL AND revoked_at IS NULL
              AND (expires_at IS NULL OR expires_at>statement_timestamp())
         ), audience AS (
            SELECT principal_id FROM grants
            UNION SELECT r.principal_id FROM link_recipients r JOIN links l ON l.id=r.link_id
         )
         SELECT i.version,pr.owner_id,t.policy_version,
            jsonb_build_object(
              'project',pr.id,'owner',pr.owner_id,'shared',pr.shared,
              'path',(SELECT jsonb_agg(jsonb_build_array(id,parent_id,title) ORDER BY id) FROM path),
              'principals',(SELECT jsonb_agg(jsonb_build_array(p.id,p.version,p.disabled_at,g.version,
                             CASE WHEN g.source='entra' THEN t.directory_version END) ORDER BY p.id)
                            FROM audience a JOIN principals p ON p.id=a.principal_id
                            LEFT JOIN groups g ON g.id=p.id),
              'grants',(SELECT jsonb_agg(jsonb_build_array(principal_id,role) ORDER BY principal_id,role) FROM grants),
              'links',(SELECT jsonb_agg(jsonb_build_array(l.id,l.restricted,l.expires_at,
                       CASE WHEN l.restricted THEN t.multi_user ELSE t.public_links END,
                       (SELECT jsonb_agg(r.principal_id ORDER BY r.principal_id)
                        FROM link_recipients r WHERE r.link_id=l.id)) ORDER BY l.id) FROM links l)
            ) AS audience,
            (SELECT count(*) FROM links) AS n_links,
            (SELECT count(*) FROM grants) AS n_grants,
            ARRAY(SELECT jsonb_build_object('name',p.display_name,'role',g.role)
                  FROM grants g JOIN principals p ON p.id=g.principal_id
                  WHERE pr.owner_id=$3 ORDER BY p.id,g.role) AS visible_grants,
            (pr.shared OR pr.owner_id<>$3 OR EXISTS(SELECT FROM grants WHERE principal_id<>$3)
                 OR EXISTS(SELECT FROM links)) AS shared
         FROM items i JOIN projects pr ON pr.id=i.project_id CROSS JOIN site t
         WHERE i.id=$1 AND pr.id=$2 AND i.trash_id IS NULL",
    )
    .bind(draft.page_id)
    .bind(draft.project_id)
    .bind(actor.user_id)
    .fetch_one(db)
    .await?;
    let owner = context.try_get::<Uuid, _>("owner_id")? == actor.user_id;
    let audience = json!({"shared":context.try_get::<bool,_>("shared")?,
        "live_links":context.try_get::<i64,_>("n_links")?,"grant_count":context.try_get::<i64,_>("n_grants")?,
        "grants":context.try_get::<Vec<Value>,_>("visible_grants")?});
    let conditions = json!({
        "page_id":draft.page_id,"submission_id":draft.submission_id,"manifest_hash":draft.manifest_hash,
        "base_revision":draft.base_revision,"live_revision":draft.live_revision,
        "item_version":context.try_get::<i64,_>("version")?,
        "policy_version":context.try_get::<i64,_>("policy_version")?,
        "audience_hash":hex::encode(digest(&serde_json::to_vec(&context.try_get::<Value,_>("audience")?)?)),
        "author_authorized":draft.author_authorized,"blocked":draft.blocked,"withdrawn":draft.withdrawn,
        "live_withdrawn":draft.live_withdrawn
    });
    Ok((conditions, audience, owner))
}

async fn comparison(db: &mut PgConnection, draft: &Draft) -> Result<Vec<Value>> {
    if draft.withdrawn {
        return Ok(Vec::new());
    }
    let old = if let Some(revision) = draft.live_revision {
        let (package, blocked) = read::publication(db, draft.page_id, revision).await?;
        (!blocked).then_some(package)
    } else {
        None
    };
    let rows = sqlx::query(
        "WITH before AS (SELECT * FROM package_files WHERE package_id=$1),
              after AS (SELECT * FROM package_files WHERE package_id=$2)
            SELECT path,coalesce(a.media_type,b.media_type) AS mime,
               octet_length(bb.bytes) AS old_size,octet_length(ab.bytes) AS new_size,
               encode(b.digest,'hex') AS old_hash,encode(a.digest,'hex') AS new_hash,
               CASE WHEN a.digest IS DISTINCT FROM b.digest
                    THEN substring(bb.bytes FROM 1 FOR 8192) END AS old_sample,
               CASE WHEN a.digest IS DISTINCT FROM b.digest
                    THEN substring(ab.bytes FROM 1 FOR 8192) END AS new_sample
              FROM before b FULL JOIN after a USING(path)
              LEFT JOIN blobs bb ON bb.digest=b.digest LEFT JOIN blobs ab ON ab.digest=a.digest
              ORDER BY path COLLATE \"C\"",
    )
    .bind(old)
    .bind(draft.package_id)
    .fetch_all(db)
    .await?;
    let mut budget = 128 * 1024;
    let mut files = Vec::with_capacity(rows.len());
    for row in rows {
        let mime: String = row.try_get("mime")?;
        let old: Option<String> = row.try_get("old_hash")?;
        let new: Option<String> = row.try_get("new_hash")?;
        let previous: Option<i32> = row.try_get("old_size")?;
        let size: Option<i32> = row.try_get("new_size")?;
        let change = match (&old, &new) {
            (None, _) => "added",
            (_, None) => "removed",
            (a, b) if a == b => "unchanged",
            _ => "changed",
        };
        let mut file = json!({"path":row.try_get::<String,_>("path")?,"media_type":mime,"change":change,
            "size":size.or(previous),"sha256":new.or(old.clone()),"old_size":previous,"old_sha256":old});
        if package::is_text(&mime) && change != "unchanged" {
            for (sample, key, len) in [
                ("old_sample", "old_text", previous),
                ("new_sample", "new_text", size),
            ] {
                if let Some(bytes) = row.try_get::<Option<&[u8]>, _>(sample)? {
                    let mut n = budget.min(bytes.len());
                    // The byte budget can split a UTF-8 scalar. Never invent
                    // a replacement character in a source comparison.
                    if let Err(error) = std::str::from_utf8(&bytes[..n]) {
                        n = error.valid_up_to();
                    }
                    if n > 0 || bytes.is_empty() {
                        file[key] =
                            json!(std::str::from_utf8(&bytes[..n]).map_err(|_| Error::internal())?);
                    }
                    if n < len.unwrap_or(0) as usize {
                        file["truncated"] = json!(true);
                    }
                    budget -= n;
                }
            }
        }
        files.push(file);
    }
    Ok(files)
}

pub(super) async fn review(
    db: &mut PgConnection,
    actor: &Actor,
    draft: &Draft,
    value: &mut Value,
    prepared: Option<Prepared>,
) -> Result<()> {
    let (conditions, audience, owner) = review_context(db, actor, draft).await?;
    value["can_trash"] = json!(
        owner
            && draft.status == "rejected"
            && draft.live_revision.is_none()
            && crate::library::rejected_only(db, draft.page_id).await?
    );
    value["expected_version"] = conditions["item_version"].clone();
    value["live_withdrawn"] = json!(draft.live_withdrawn);
    value["preconditions"] = conditions;
    value["audience"] = audience;
    value["files"] = json!(comparison(db, draft).await?);
    value["can_publish"] = json!(
        draft.status == "pending"
            && draft.can_review
            && !draft.blocked
            && !draft.withdrawn
            && draft.live_revision == draft.base_revision
    );
    value["author_warning"] = if draft.blocked {
        json!(
            "The author or their submitting credential is blocked. Reject this proposal and request a new submission."
        )
    } else if !draft.author_authorized {
        json!("The author no longer has permission to contribute here.")
    } else {
        Value::Null
    };
    value["warnings"] = if draft.withdrawn {
        json!(["This package was withdrawn."])
    } else {
        let prepared = prepared.ok_or_else(stale)?;
        if prepared.source != Source::Stored(draft.package_id) {
            return Err(stale());
        }
        json!(prepared.warnings)
    };
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Decision {
    operation_id: Uuid,
    submission_id: Uuid,
    preconditions: Value,
    note: Option<String>,
}

async fn lock_draft(
    db: &mut PgConnection,
    actor: &Actor,
    id: Uuid,
    publish: bool,
) -> Result<Draft> {
    let (project, page, first): (Uuid, Uuid, bool) = sqlx::query_as(
        "SELECT i.project_id,i.id,s.base_no IS NULL FROM submissions s
           JOIN items i ON s.page_id=i.id WHERE s.id=$1",
    )
    .bind(id)
    .fetch_one(&mut *db)
    .await?;
    lock_project(db, project, publish && first).await?;
    lock_page(db, project, page).await?;
    sqlx::query("SELECT id FROM submissions WHERE id=$1 FOR UPDATE")
        .bind(id)
        .fetch_one(&mut *db)
        .await?;
    read::draft(db, actor, id).await
}

async fn invalidate(db: &mut PgConnection, id: Uuid) -> Result<()> {
    sqlx::query("DELETE FROM view_tickets WHERE draft_id=$1")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

async fn decide(
    app: &App,
    db: &mut PgConnection,
    actor: &Actor,
    publish: bool,
    request: Decision,
    prepared: Option<Prepared>,
) -> Result<Value> {
    let draft = lock_draft(db, actor, request.submission_id, publish).await?;
    if draft.status == "working" {
        return Err(Error::missing());
    }
    if !draft.can_review {
        return Err(Error::forbidden());
    }
    if draft.status != "pending" {
        return Err(stale());
    }
    // Only publication releases content to readers. A reviewer with current
    // authority can decline the exact proposal even if its audience changed.
    if publish {
        if draft.live_revision != draft.base_revision
            || review_context(db, actor, &draft).await?.0 != request.preconditions
        {
            return Err(stale());
        }
    } else {
        for (field, expected) in [
            ("page_id", json!(draft.page_id)),
            ("submission_id", json!(draft.submission_id)),
            ("manifest_hash", json!(draft.manifest_hash)),
            ("base_revision", json!(draft.base_revision)),
        ] {
            if request.preconditions.get(field) != Some(&expected) {
                return Err(stale());
            }
        }
    }
    if request
        .note
        .as_ref()
        .is_some_and(|note| note.chars().count() > 2000 || note.contains('\0'))
    {
        return Err(Error::bad(
            "Use a decision note of at most 2,000 characters.",
        ));
    }
    if publish && draft.blocked {
        return Err(Error::conflict(
            "author_blocked",
            "The author or submitting credential has been blocked. Request a new submission.",
        ));
    }
    if publish && draft.withdrawn {
        return Err(withdrawn());
    }
    let state = if publish { "published" } else { "rejected" };
    if sqlx::query("UPDATE submissions SET state=$2::text::decision,decided_by=$3,decided_at=clock_timestamp(),decision_note=$4
        WHERE id=$1 AND state='pending'").bind(draft.submission_id).bind(state).bind(actor.credential_id)
        .bind(request.note).execute(&mut *db).await?.rows_affected()!=1 {return Err(stale());}
    if publish {
        let prepared = prepared.as_ref().ok_or_else(stale)?;
        if prepared.source != Source::Stored(draft.package_id)
            || hex::encode(&prepared.manifest.hash) != draft.manifest_hash
        {
            return Err(stale());
        }
        let enabled = sqlx::query_scalar("SELECT index_text FROM site")
            .fetch_one(&mut *db)
            .await?;
        submit::publish_locked(
            db,
            actor,
            draft.page_id,
            draft.base_revision,
            draft.submission_id,
            submit::projection(prepared, enabled)?,
        )
        .await?;
    } else {
        invalidate(db, draft.submission_id).await?;
    }
    let response = read::draft(db, actor, draft.submission_id)
        .await?
        .json(app, actor);
    Ok(with_receipt(response, request.operation_id, &[]))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Discard {
    operation_id: Uuid,
    submission_id: Uuid,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Submit {
    operation_id: Uuid,
    submission_id: Uuid,
    manifest_hash: String,
    supersedes_pending_id: Option<Uuid>,
}

/// A working copy may be explicitly rebased onto a newer locked head.
/// Superseding a pending proposal requires the same live base.
pub(super) async fn close_own(
    db: &mut PgConnection,
    actor: &Actor,
    page: Uuid,
    base: Option<i64>,
    submission: Uuid,
    working: bool,
) -> Result<()> {
    let state = if working { "working" } else { "pending" };
    let changes = sqlx::query(
        "UPDATE submissions s SET state='superseded',decided_at=clock_timestamp(),decided_by=$2
        FROM credentials c WHERE s.id=$1 AND s.submitted_by=c.id AND c.user_id=$3 AND s.page_id=$4
           AND ($6::text='working' OR s.base_no IS NOT DISTINCT FROM $5)
           AND s.state=$6::text::decision",
    )
    .bind(submission)
    .bind(actor.credential_id)
    .bind(actor.user_id)
    .bind(page)
    .bind(base)
    .bind(state)
    .execute(&mut *db)
    .await?
    .rows_affected();
    if changes != 1 {
        return Err(stale());
    }
    invalidate(db, submission).await
}

async fn submit_editor(
    app: &App,
    db: &mut PgConnection,
    actor: &Actor,
    request: Submit,
    prepared: Option<Prepared>,
) -> Result<Value> {
    let draft = lock_draft(db, actor, request.submission_id, false).await?;
    if draft.user_id != actor.user_id {
        return Err(Error::missing());
    }
    if draft.status != "working" || draft.manifest_hash != request.manifest_hash || draft.blocked {
        return Err(stale());
    }
    if draft.withdrawn {
        return Err(withdrawn());
    }
    check_base(draft.live_revision, draft.base_revision)?;
    let prepared = prepared.ok_or_else(stale)?;
    if prepared.source != Source::Stored(draft.package_id) {
        return Err(stale());
    }
    if let Some(id) = request.supersedes_pending_id {
        close_own(db, actor, draft.page_id, draft.base_revision, id, false).await?;
    }
    if sqlx::query("UPDATE submissions SET state='pending' WHERE id=$1 AND state='working'")
        .bind(draft.submission_id)
        .execute(&mut *db)
        .await?
        .rows_affected()
        != 1
    {
        return Err(stale());
    }
    invalidate(db, draft.submission_id).await?;
    let response = read::draft(db, actor, draft.submission_id)
        .await?
        .json(app, actor);
    Ok(with_receipt(
        response,
        request.operation_id,
        &prepared.warnings,
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WithdrawPreview {
    page_id: Uuid,
    revision: i64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Withdraw {
    operation_id: Uuid,
    page_id: Uuid,
    revision: i64,
    reason: String,
    preconditions: Value,
}

async fn withdrawal(
    app: &App,
    db: &mut PgConnection,
    actor: &Actor,
    input: &Value,
    commit: bool,
) -> Result<Value> {
    let (page, revision, request) = if commit {
        let r: Withdraw = parse(input)?;
        if r.reason.trim().is_empty() || r.reason.chars().count() > 500 || r.reason.contains('\0') {
            return Err(Error::bad(
                "Provide a withdrawal reason of at most 500 characters.",
            ));
        }
        (r.page_id, r.revision, Some(r))
    } else {
        let r: WithdrawPreview = parse(input)?;
        (r.page_id, r.revision, None)
    };
    let project = project_for(db, page, "page").await?;
    if commit {
        lock_project(db, project, true).await?;
        lock_page(db, project, page).await?;
    }
    required_role(db, actor, project, Some(page), Role::Owner).await?;
    let (package, blocked) = read::publication(db, page, revision).await?;
    if blocked {
        return Err(withdrawn());
    }
    let revisions: Vec<i64> = sqlx::query_scalar(
        "SELECT p.revision_no FROM publications p JOIN submissions s
      ON p.submission_id=s.id WHERE p.page_id=$1 AND s.package_id=$2 ORDER BY revision_no",
    )
    .bind(page)
    .bind(package)
    .fetch_all(&mut *db)
    .await?;
    let (head,version,tree,access):(i64,i64,i64,i64)=sqlx::query_as("SELECT h.live_no,i.version,p.tree_version,p.access_version
         FROM items i JOIN page_heads h ON i.id=h.page_id JOIN projects p ON i.project_id=p.id WHERE i.id=$1")
         .bind(page).fetch_one(&mut *db).await?;
    let links: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM share_links WHERE page_id=$1 AND revoked_at IS NULL
        AND coalesce(snapshot_no,$2)=ANY($3::bigint[]) ORDER BY id",
    )
    .bind(page)
    .bind(head)
    .bind(&revisions)
    .fetch_all(&mut *db)
    .await?;
    let affected_head = revisions.contains(&head);
    let impact = json!({"purpose":"withdrawal","project_id":project,"page_id":page,"revision":revision,"package_id":package,
        "revisions":revisions,"live_revision":head,"item_version":version,"tree_version":tree,"access_version":access,"links":links});
    let mut result = json!({"page_id":page,"project_id":project,"revisions":revisions,"live_revision":head,"affects_live":affected_head,"link_count":links.len()});
    let Some(r) = request else {
        result["preconditions"] =
            json!({"confirmation":confirmation::issue(app,actor,&impact)?,"item_version":version});
        return Ok(result);
    };
    confirmation::verify(
        app,
        actor,
        &impact,
        r.preconditions["confirmation"].as_str().ok_or_else(stale)?,
    )?;
    if r.preconditions["item_version"] != json!(version) {
        return Err(stale());
    }
    sqlx::query("INSERT INTO withdrawals(package_id,withdrawn_by,reason) VALUES($1,$2,$3)")
        .bind(package)
        .bind(actor.user_id)
        .bind(r.reason)
        .execute(&mut *db)
        .await?;
    sqlx::query("UPDATE share_links SET revoked_at=clock_timestamp() WHERE id=ANY($1::uuid[])")
        .bind(&links)
        .execute(&mut *db)
        .await?;
    sqlx::query(
        "DELETE FROM view_tickets WHERE page_id=$1 AND (revision_no=ANY($2::bigint[]) OR
       link_id=ANY($3::uuid[]) OR draft_id IN (SELECT id FROM submissions WHERE package_id=$4))",
    )
    .bind(page)
    .bind(&revisions)
    .bind(&links)
    .bind(package)
    .execute(&mut *db)
    .await?;
    if affected_head {
        remove_text(db, page).await?;
    }
    sqlx::query("UPDATE items SET version=version+1,changed_at=clock_timestamp() WHERE id=$1")
        .bind(page)
        .execute(&mut *db)
        .await?;
    sqlx::query("UPDATE projects SET tree_version=tree_version+1,access_version=access_version+1 WHERE id=$1").bind(project).execute(db).await?;
    result["operation_id"] = json!(r.operation_id);
    Ok(result)
}

pub(super) async fn handle(
    app: &App,
    db: &mut PgConnection,
    actor: &Actor,
    op: &str,
    input: &Value,
    prepared: Option<Prepared>,
) -> Result<Value> {
    actor.require_session()?;
    match op {
        "publish" | "reject" => {
            decide(app, db, actor, op == "publish", parse(input)?, prepared).await
        }
        "editor_submit" => submit_editor(app, db, actor, parse(input)?, prepared).await,
        "editor_discard" => {
            let r: Discard = parse(input)?;
            let d = lock_draft(db, actor, r.submission_id, false).await?;
            if d.status != "working" || d.user_id != actor.user_id {
                return Err(Error::missing());
            }
            close_own(db, actor, d.page_id, d.base_revision, d.submission_id, true).await?;
            let mut value = d.json(app, actor);
            value["status"] = json!("superseded");
            value["can_edit"] = json!(false);
            Ok(with_receipt(value, r.operation_id, &[]))
        }
        "withdraw" | "withdraw_preview" => {
            withdrawal(app, db, actor, input, op == "withdraw").await
        }
        _ => Err(Error::missing()),
    }
}
