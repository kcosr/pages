//! A transaction owns its operation key, authorization check, mutations, audit
//! and replay result. The caller never sees a success before COMMIT.
use crate::{
    Actor, App, Error, Result, Role, account, auth, digest, library, parse, publishing,
    registry::{self, Access, Domain, Mode, Operation},
    sharing,
};
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

fn id(input: &Value, key: &str) -> Option<Uuid> {
    input.get(key)?.as_str()?.parse().ok()
}
fn hash(app: &App, op: &str, input: &Value) -> Result<Vec<u8>> {
    let data = serde_json::to_vec(&(op, input))?;
    // A database backup must not contain an unsalted password verifier in a receipt.
    if input.get("password").is_some() || input.get("current_password").is_some() {
        let mut mac = Hmac::<Sha256>::new_from_slice(app.config.cursor_key.as_bytes())
            .map_err(|_| Error::internal())?;
        mac.update(b"pages/operation/v1");
        mac.update(&data);
        Ok(mac.finalize().into_bytes().to_vec())
    } else {
        Ok(digest(&data))
    }
}
/// Acquire the deterministic guard locks (`advisory` -> `site` -> `users ORDER BY id`
/// -> `credentials ORDER BY id`) in one SQL statement before taking a fresh
/// READ COMMITTED snapshot in `auth::recheck`.
pub(crate) async fn lock_guard(
    db: &mut PgConnection,
    global: bool,
    exclusive: bool,
    advisory: Option<&str>,
    users: &[Uuid],
    creds: &[Uuid],
) -> Result<()> {
    let sql = match (global, exclusive) {
        (false, false) => {
            "WITH
             adv AS MATERIALIZED (
                 SELECT pg_advisory_xact_lock(hashtextextended($1, 30)) WHERE $1 IS NOT NULL
             ),
             lock_site AS MATERIALIZED (
                 SELECT singleton FROM site WHERE (SELECT count(*) FROM adv) >= 0 FOR SHARE
             ),
             lock_users AS MATERIALIZED (
                 SELECT id FROM users
                 WHERE id = ANY($2) AND (SELECT count(*) FROM lock_site) = 1
                 ORDER BY id FOR SHARE
             ),
             lock_creds AS MATERIALIZED (
                 SELECT id FROM credentials
                 WHERE id = ANY($3) AND (SELECT count(*) FROM lock_users) >= 0
                 ORDER BY id FOR SHARE
             )
             SELECT (SELECT count(*) FROM lock_site)
                  + (SELECT count(*) FROM lock_users)
                  + (SELECT count(*) FROM lock_creds)"
        }
        (true, false) => {
            "WITH
             adv AS MATERIALIZED (
                 SELECT pg_advisory_xact_lock(hashtextextended($1, 30)) WHERE $1 IS NOT NULL
             ),
             lock_site AS MATERIALIZED (
                 SELECT singleton FROM site WHERE (SELECT count(*) FROM adv) >= 0 FOR UPDATE
             ),
             lock_users AS MATERIALIZED (
                 SELECT id FROM users
                 WHERE id = ANY($2) AND (SELECT count(*) FROM lock_site) = 1
                 ORDER BY id FOR SHARE
             ),
             lock_creds AS MATERIALIZED (
                 SELECT id FROM credentials
                 WHERE id = ANY($3) AND (SELECT count(*) FROM lock_users) >= 0
                 ORDER BY id FOR SHARE
             )
             SELECT (SELECT count(*) FROM lock_site)
                  + (SELECT count(*) FROM lock_users)
                  + (SELECT count(*) FROM lock_creds)"
        }
        (false, true) => {
            "WITH
             adv AS MATERIALIZED (
                 SELECT pg_advisory_xact_lock(hashtextextended($1, 30)) WHERE $1 IS NOT NULL
             ),
             lock_site AS MATERIALIZED (
                 SELECT singleton FROM site WHERE (SELECT count(*) FROM adv) >= 0 FOR SHARE
             ),
             lock_users AS MATERIALIZED (
                 SELECT id FROM users
                 WHERE id = ANY($2) AND (SELECT count(*) FROM lock_site) = 1
                 ORDER BY id FOR UPDATE
             ),
             lock_creds AS MATERIALIZED (
                 SELECT id FROM credentials
                 WHERE id = ANY($3) AND (SELECT count(*) FROM lock_users) >= 0
                 ORDER BY id FOR UPDATE
             )
             SELECT (SELECT count(*) FROM lock_site)
                  + (SELECT count(*) FROM lock_users)
                  + (SELECT count(*) FROM lock_creds)"
        }
        (true, true) => {
            "WITH
             adv AS MATERIALIZED (
                 SELECT pg_advisory_xact_lock(hashtextextended($1, 30)) WHERE $1 IS NOT NULL
             ),
             lock_site AS MATERIALIZED (
                 SELECT singleton FROM site WHERE (SELECT count(*) FROM adv) >= 0 FOR UPDATE
             ),
             lock_users AS MATERIALIZED (
                 SELECT id FROM users
                 WHERE id = ANY($2) AND (SELECT count(*) FROM lock_site) = 1
                 ORDER BY id FOR UPDATE
             ),
             lock_creds AS MATERIALIZED (
                 SELECT id FROM credentials
                 WHERE id = ANY($3) AND (SELECT count(*) FROM lock_users) >= 0
                 ORDER BY id FOR UPDATE
             )
             SELECT (SELECT count(*) FROM lock_site)
                  + (SELECT count(*) FROM lock_users)
                  + (SELECT count(*) FROM lock_creds)"
        }
    };
    sqlx::query_scalar::<_, i64>(sql)
        .bind(advisory)
        .bind(users)
        .bind(creds)
        .fetch_one(db)
        .await?;
    Ok(())
}

pub async fn guard(
    db: &mut PgConnection,
    a: &Actor,
    spec: &Operation,
    input: &Value,
) -> Result<()> {
    if spec.mode == Mode::Read {
        return auth::recheck(db, a).await;
    }
    let advisory = if spec.idempotent() {
        let key: Uuid = parse(&input["operation_id"])?;
        Some(format!("{}/{}", a.user_id, key))
    } else {
        None
    };
    let global = spec.mode == Mode::Global;
    let exclusive = matches!(
        spec.name,
        "start_upload" | "password" | "revoke_token" | "disconnect"
    );
    let mut users = vec![a.user_id];
    let mut creds = vec![a.credential_id];
    if matches!(spec.name, "publish" | "reject") {
        let submission: Uuid = parse(&input["submission_id"])?;
        // Lock advisory + site first, then resolve the author's user/credential
        // before taking ordered user and credential locks in one statement.
        if let Some((user, cred)) = sqlx::query_as::<_, (Uuid, Uuid)>(
            "WITH
             adv AS MATERIALIZED (
                 SELECT pg_advisory_xact_lock(hashtextextended($1, 30)) WHERE $1 IS NOT NULL
             ),
             lock_site AS MATERIALIZED (
                 SELECT singleton FROM site WHERE (SELECT count(*) FROM adv) >= 0 FOR SHARE
             )
             SELECT c.user_id, c.id
             FROM submissions s JOIN credentials c ON c.id = s.submitted_by
             WHERE s.id = $2 AND (SELECT count(*) FROM lock_site) = 1",
        )
        .bind(advisory.as_deref())
        .bind(submission)
        .fetch_optional(&mut *db)
        .await?
        {
            users.push(user);
            creds.push(cred);
        }
        sqlx::query_scalar::<_, i64>(
            "WITH
             lock_users AS MATERIALIZED (
                 SELECT id FROM users WHERE id = ANY($1) ORDER BY id FOR SHARE
             ),
             lock_creds AS MATERIALIZED (
                 SELECT id FROM credentials
                 WHERE id = ANY($2) AND (SELECT count(*) FROM lock_users) >= 0
                 ORDER BY id FOR SHARE
             )
             SELECT (SELECT count(*) FROM lock_users) + (SELECT count(*) FROM lock_creds)",
        )
        .bind(&users)
        .bind(&creds)
        .fetch_one(&mut *db)
        .await?;
        return auth::recheck(db, a).await;
    }
    match spec.name {
        "revoke_token" => creds.push(parse(&input["token_id"])?),
        "disconnect" => creds.push(parse(&input["id"])?),
        _ => (),
    }
    lock_guard(db, global, exclusive, advisory.as_deref(), &users, &creds).await?;
    auth::recheck(db, a).await
}

#[derive(sqlx::FromRow)]
struct Receipt {
    credential_id: Uuid,
    project_id: Option<Uuid>,
    item_id: Option<Uuid>,
    action: String,
    request_hash: Vec<u8>,
    result: Value,
}

async fn lookup(
    db: &mut PgConnection,
    a: &Actor,
    operation_id: Uuid,
    expected: Option<(&str, &[u8])>,
) -> Result<Option<Value>> {
    let Some(mut r)=sqlx::query_as::<_,Receipt>("SELECT credential_id,project_id,item_id,action,request_hash::bytea,result FROM receipts WHERE user_id=$1 AND operation_id=$2")
        .bind(a.user_id).bind(operation_id).fetch_optional(&mut *db).await? else{return Ok(None)};
    let op = registry::lookup(&r.action)?;
    match op.access {
        Access::Agent => {
            if !op.tool.is_some_and(|t| t.visible_to(a)) {
                return Err(Error::missing());
            }
        }
        Access::Admin => a.require_admin()?,
        Access::TeamAdmin => {
            a.require_multi()?;
            a.require_admin()?
        }
        Access::Team => {
            a.require_multi()?;
            a.require_session()?
        }
        _ => a.require_session()?,
    }
    if let Some(project) = r.project_id
        && !matches!(op.name, "request_recovery" | "create_project")
    {
        if !a.allows(project) {
            return Err(Error::missing());
        }
        let mut item = r.item_id;
        if matches!(op.name, "start_upload" | "seal_upload") {
            if a.credential_id != r.credential_id {
                return Err(Error::missing());
            }
            item=sqlx::query_scalar("SELECT coalesce(target_page_id,parent_id) FROM uploads WHERE id=$1 AND credential_id=$2 AND expires_at>now()")
                .bind(id(&r.result,"upload_id")).bind(a.credential_id).fetch_optional(&mut *db).await?.flatten();
        }
        let role = library::role(db, a, project, item).await?;
        // Only retain ancestry which remains visible. The immutable operation result
        // may predate a transfer or a change from library access to an item grant.
        if let Some(original) = id(&r.result, "project_id")
            && (original != project || library::role(db, a, project, None).await? == Role::None)
        {
            r.result["project_id"] = Value::Null;
        }
        if let Some(parent) = id(&r.result, "parent_id")
            && library::role(db, a, project, Some(parent)).await? == Role::None
        {
            r.result["parent_id"] = Value::Null;
        }
        let min = match op.name {
            "create_page" | "update_page" | "editor_submit" | "editor_save" | "editor_discard"
            | "seal_upload" | "start_upload" => Role::Contributor,
            "publish" | "reject" | "restore_revision" | "rename_item" | "move"
            | "create_folder" => Role::Manager,
            _ => Role::Owner,
        };
        if role < min {
            let owner = library::role(db, a, project, None).await? == Role::Owner;
            if !owner {
                return Err(Error::missing());
            }
        }
    }
    if let Some((name, hash)) = expected
        && (name != r.action || r.request_hash != hash)
    {
        return Err(Error::conflict(
            "operation_mismatch",
            "That operation ID was already used for different input.",
        ));
    }
    Ok(Some(r.result))
}

async fn record(
    db: &mut PgConnection,
    a: &Actor,
    op: &str,
    key: Uuid,
    fingerprint: &[u8],
    result: &Value,
    change: Option<crate::audit::Change>,
) -> Result<()> {
    let mut safe = result.clone();
    let map = safe.as_object_mut().ok_or_else(Error::internal)?;
    for sensitive in [
        "secret",
        "client_secret",
        "token",
        "ticket",
        "url",
        "csrf_token",
        "confirmation",
    ] {
        map.remove(sensitive);
    }
    let item = id(&safe, "page_id").or_else(|| id(&safe, "item_id"));
    let submission = id(&safe, "submission_id").filter(|_| item.is_some());
    let mut project = id(&safe, "project_id");
    if let Some(item) = item {
        project = Some(
            sqlx::query_scalar("SELECT project_id FROM items WHERE id=$1")
                .bind(item)
                .fetch_one(&mut *db)
                .await?,
        );
    } else if let Some(upload) = id(&safe, "upload_id") {
        project = Some(
            sqlx::query_scalar("SELECT project_id FROM uploads WHERE id=$1")
                .bind(upload)
                .fetch_one(&mut *db)
                .await?,
        );
    }
    sqlx::query("INSERT INTO receipts(user_id,credential_id,operation_id,project_id,item_id,submission_id,request_hash,action,result)
      VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)")
        .bind(a.user_id).bind(a.credential_id).bind(key).bind(project).bind(item).bind(submission).bind(fingerprint).bind(op).bind(&safe).execute(&mut *db).await?;
    let mut details = json!({"authentication":if a.session {"session"} else if a.oauth.is_some() {"oauth"} else {"agent"}});
    if let Some(client) = &a.oauth {
        details["client_id"] = json!(client);
    }
    for field in [
        "client_id",
        "enabled",
        "status",
        "id",
        "published_revision",
        "base_revision",
        "source_project_id",
        "access_version",
        "policy_version",
        "user_id",
        "source",
        "group_count",
        "generation_changed",
        "membership_ttl",
        "interval",
        "review_new",
        "review_updates",
        "version",
        "owner_id",
        "previous_owner_id",
        "disabled",
        "administrator",
        "member_count",
        "password_reset",
        "resume_personal",
        "public_links",
        "allow_empty_trash",
        "index_text",
        "allow_api_tokens",
        "revoked",
    ] {
        if let Some(val) = safe.get(field) {
            details[field] = val.clone();
        }
    }
    let group = if let Some(change) = change {
        change.finish(db, op, &safe, &mut details).await?
    } else if matches!(
        op,
        "set_members" | "set_grants" | "transfer_owner" | "revoke_link"
    ) {
        // Authority appeared after the pre-mutation read. A successful write
        // without its original grant set could produce an incomplete history.
        return Err(Error::conflict(
            "version_conflict",
            "Project access changed. Reload before saving.",
        ));
    } else {
        None
    };
    let event=sqlx::query_scalar("INSERT INTO audit_events(actor_id,credential_id,operation_id,event,project_id,item_id,submission_id,details)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8) RETURNING id").bind(a.user_id).bind(a.credential_id).bind(key).bind(op).bind(project).bind(item).bind(submission).bind(details).fetch_one(&mut *db).await?;
    if let Some(group) = group {
        crate::audit::impact(db, event, group).await?;
    }
    Ok(())
}

pub async fn commit(tx: Transaction<'_, Postgres>) -> Result<()> {
    match tx.commit().await {
        Ok(()) => Ok(()),
        Err(e) if e.as_database_error().is_some() => Err(e.into()),
        Err(_) => Err(Error::new(
            503,
            "commit_unknown",
            "Check the receipt. If absent, repeat the same request with its original operation ID.",
        )),
    }
}

pub async fn execute(app: &App, a: &Actor, op: &str, input: Value) -> Result<Value> {
    let start = std::time::Instant::now();
    let key = id(&input, "operation_id");
    let result = execute_with_retry(app, a, op, input).await;
    if let Ok(request_id) = crate::server::REQUEST_ID.try_with(|id| *id) {
        let count = result
            .as_ref()
            .ok()
            .and_then(|v| v.get("items")?.as_array())
            .map(Vec::len);
        let status = result.as_ref().err().map_or(200, |e| e.status.as_u16());
        if key.is_some() || status >= 400 || matches!(op, "search_pages" | "list_items") {
            tracing::info!(%request_id,operation_id=?key,operation=op,status,item_count=?count,
                elapsed_us=start.elapsed().as_micros() as u64, pool_size=app.pool.size(),pool_idle=app.pool.num_idle(),"operation");
        }
    }
    result
}
async fn execute_with_retry(app: &App, a: &Actor, op: &str, input: Value) -> Result<Value> {
    for attempt in 0..3 {
        let outcome = Box::pin(attempt_operation(app, a, op, input.clone())).await;
        match &outcome {
            Err(e) if e.code == "retry_transaction" && attempt < 2 => {
                let wait = 20 * (attempt + 1) + u64::from(rand::random::<u8>() % 30);
                tokio::time::sleep(std::time::Duration::from_millis(wait)).await;
            }
            Err(e)
                if !a.session
                    && matches!(e.status.as_u16(), 403 | 404)
                    && matches!(e.code.as_str(), "not_found" | "forbidden") =>
            {
                // Give the same hint for every inaccessible ID. The response
                // depends only on this caller, never on hidden resources.
                if sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT FROM entra_users e
                    CROSS JOIN site s WHERE e.user_id=$1 AND e.blocked_at IS NULL AND
                    s.microsoft_enabled AND NOT s.directory_enabled AND e.valid_until<=statement_timestamp())")
                    .bind(a.user_id).fetch_one(&app.pool).await?{
                    return Err(auth::microsoft_sign_in_required(app))
                }
                return outcome;
            }
            _ => return outcome,
        }
    }
    unreachable!()
}

async fn attempt_operation(app: &App, a: &Actor, op: &str, mut input: Value) -> Result<Value> {
    let spec = registry::lookup(op)?;
    spec.check(a, &input)?;
    if !input.is_object() {
        return Err(Error::bad("Expected an object."));
    }
    let key = if spec.idempotent() {
        Some((
            parse::<Uuid>(&input["operation_id"])?,
            hash(app, op, &input)?,
        ))
    } else {
        None
    };
    // Fast replay check also avoids reading expired staging or superseded submissions.
    if let Some((key, ref hash)) = key
        && sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT FROM receipts WHERE user_id=$1 AND operation_id=$2)",
        )
        .bind(a.user_id)
        .bind(key)
        .fetch_one(&app.pool)
        .await?
    {
        let mut tx = app.pool.begin().await?;
        guard(&mut tx, a, spec, &input).await?;
        let result = lookup(&mut tx, a, key, Some((op, hash))).await;
        tx.rollback().await?;
        return result?.ok_or_else(Error::missing);
    }
    match op {
        "principals" => {
            // Ordinary users can own personal pages too. Bound interactive
            // name lookups across tabs, new sessions and all serving replicas.
            auth::throttle(&app.pool, op, &a.credential_id.to_string(), 30, 60).await?;
            auth::throttle(&app.pool, "picker_user", &a.user_id.to_string(), 120, 600).await?;
        }
        "create_token" | "start_upload" | "password" => {
            let max = match op {
                "password" => 6,
                "create_token" => 20,
                _ => 60,
            };
            auth::throttle(&app.pool, op, &a.credential_id.to_string(), max, 60).await?;
        }
        _ => {}
    }
    app.config.check_sizes(op, &input)?;
    let prepared = if spec.domain == Domain::Publishing {
        Box::pin(publishing::prepare(app, a, op, &input)).await?
    } else {
        None
    };
    let directory = if spec.domain == Domain::Directory {
        Some(Box::pin(crate::microsoft::admin::prepare(app, op, &input)).await?)
    } else {
        None
    };
    let mut verifier = None;
    let mut previous = None;
    if matches!(op, "password" | "create_user" | "update_user") {
        let m = input.as_object_mut().unwrap();
        if op == "password" {
            let current: String =
                parse(&m.remove("current_password").ok_or_else(Error::forbidden)?)?;
            let encoded: Option<String> =
                sqlx::query_scalar("SELECT password_hash FROM users WHERE id=$1")
                    .bind(a.user_id)
                    .fetch_one(&app.pool)
                    .await?;
            auth::check_password(encoded.clone(), current)
                .await
                .map_err(|e| {
                    if e.status == 401 {
                        Error::new(403, "password_incorrect", "Check the current password.")
                    } else {
                        e
                    }
                })?;
            previous = encoded;
        }
        if let Some(v) = m.remove("password") {
            verifier = Some(auth::hash_password(v.as_str().ok_or_else(Error::forbidden)?).await?)
        }
    }
    let mut tx = if spec.mode == Mode::Read {
        app.pool
            .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ")
            .await?
    } else {
        app.pool.begin().await?
    };
    guard(&mut tx, a, spec, &input).await?;
    if let Some(previous) = previous
        && !sqlx::query_scalar::<_, bool>(
            "SELECT password_hash IS NOT DISTINCT FROM $2 FROM users WHERE id=$1",
        )
        .bind(a.user_id)
        .bind(previous)
        .fetch_one(&mut *tx)
        .await?
    {
        return Err(Error::forbidden());
    }
    if op == "get_operation" {
        let result = lookup(&mut tx, a, parse(&input["operation_id"])?, None).await;
        tx.rollback().await?;
        return result?.ok_or_else(Error::missing);
    }
    if let Some((key, ref hash)) = key
        && let Some(value) = lookup(&mut tx, a, key, Some((op, hash))).await?
    {
        tx.rollback().await?;
        return Ok(value);
    }
    if spec.domain != Domain::Publishing && spec.idempotent() {
        input.as_object_mut().unwrap().remove("operation_id");
    }
    let db = &mut *tx;
    let change = crate::audit::before(db, a, op, &input).await?;
    let mut result = match spec.domain {
        Domain::Library => Box::pin(library::run(app, db, a, op, &input)).await?,
        Domain::Publishing => Box::pin(publishing::run(app, db, a, op, &input, prepared)).await?,
        Domain::Directory => {
            Box::pin(crate::microsoft::admin::run(
                app,
                db,
                directory.ok_or_else(Error::internal)?,
            ))
            .await?
        }
        Domain::OAuth => Box::pin(crate::oauth::manage(db, a, op, &input)).await?,
        Domain::Recovery => crate::recovery::run(db, a, op, &input).await?,
        Domain::Diagnostics => crate::monitor::diagnostics(app, db, a, &input).await?,
        Domain::Account if spec.access == Access::TeamAdmin => {
            crate::people::run(db, a, op, &input, verifier.as_deref()).await?
        }
        Domain::Account => account::run(db, a, op, &input, verifier.as_deref()).await?,
        Domain::Sharing => Box::pin(sharing::run(app, db, a, op, &input)).await?,
        _ => return Err(Error::missing()),
    };
    if matches!(op, "create_page" | "update_page")
        && let Some(upload) = input.get("upload_id")
    {
        result["upload_id"] = upload.clone();
    }
    if let Some((key, hash)) = key {
        record(db, a, op, key, &hash, &result, change).await?;
    }
    commit(tx).await?;
    if spec.domain == Domain::Directory && spec.idempotent() {
        app.microsoft.wake.notify_one();
    }
    Ok(result)
}
