//! Per-person observations replace complete sets. Graph I/O never takes a
//! transaction or a pool connection on the wire.
use super::{
    Observation, Site, enabled_groups, mappings,
    provider::{Failure, Person, Registration},
};
use crate::{App, Result, audit, auth};
use jiff::{SignedDuration, Timestamp};
use jiff_sqlx::ToSqlx;
use serde_json::json;
use sqlx::{PgConnection, PgPool};
use std::time::Duration;
use tokio::task::JoinHandle;
use uuid::Uuid;

pub(super) async fn provision(
    db: &mut PgConnection,
    site: &Site,
    object: Uuid,
    name: &str,
    admission: &str,
) -> Result<Uuid> {
    let id = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO principals(kind,display_name) VALUES('user',$1) RETURNING id",
    )
    .bind(name)
    .fetch_one(&mut *db)
    .await?;
    sqlx::query("INSERT INTO users(id) VALUES($1)")
        .bind(id)
        .execute(&mut *db)
        .await?;
    sqlx::query("INSERT INTO projects(name,owner_id,shared) VALUES('My pages',$1,false)")
        .bind(id)
        .execute(&mut *db)
        .await?;
    sqlx::query("INSERT INTO entra_users(user_id,tenant_id,object_id,admission,directory_version,next_refresh_at)
        VALUES($1,$2,$3,$4,$5,CASE WHEN $6 THEN now() END)")
        .bind(id).bind(site.tenant_id).bind(object).bind(admission).bind(site.directory_version)
        .bind(site.directory_enabled).execute(&mut *db).await?;
    Ok(id)
}

pub(super) fn deadline(at: Timestamp, ttl: Option<i32>) -> Option<Timestamp> {
    ttl.map(|s| at + SignedDuration::from_secs(i64::from(s)))
}

/// Caller owns site, user and identity locks and has checked the observation
/// sequence. Expiry is always measured from the issuer's observation.
pub(super) async fn replace(
    db: &mut PgConnection,
    site: &Site,
    id: Uuid,
    seq: i64,
    obs: &Observation,
) -> Result<()> {
    let until = if !site.directory_enabled && obs.error.is_none() {
        deadline(obs.at, site.external_membership_ttl_seconds)
    } else {
        None
    };
    let prior = audit::directory_groups(db, id).await?;
    let was_blocked: bool =
        sqlx::query_scalar("SELECT blocked_at IS NOT NULL FROM entra_users WHERE user_id=$1")
            .bind(id)
            .fetch_one(&mut *db)
            .await?;
    sqlx::query("DELETE FROM entra_members WHERE user_id=$1")
        .bind(id)
        .execute(&mut *db)
        .await?;
    if obs.error.is_none() && !obs.memberships.is_empty() {
        sqlx::query("INSERT INTO entra_members(user_id,tenant_id,group_id)
            SELECT $1,g.tenant_id,g.group_id FROM entra_groups g JOIN principals p ON p.id=g.group_id
            WHERE g.tenant_id=$2 AND g.object_id=ANY($3) AND p.disabled_at IS NULL")
            .bind(id).bind(site.tenant_id).bind(&obs.memberships).execute(&mut *db).await?;
    }
    sqlx::query("UPDATE entra_users SET observation_source=$2,directory_version=$3,applied_seq=$4,
        observed_at=$5,valid_until=$6,groups_complete=$7,last_attempt_at=now(),last_error_code=$8,
        next_refresh_at=CASE WHEN $9 THEN now()+make_interval(secs=>$10::int) END,refresh_lease_until=NULL,
        blocked_at=CASE WHEN $9 THEN NULL ELSE blocked_at END
        WHERE user_id=$1").bind(id).bind(site.source()).bind(site.directory_version).bind(seq)
        .bind(obs.at.to_sqlx()).bind(until.map(|v| v.to_sqlx())).bind(obs.error.is_none()).bind(obs.error).bind(site.directory_enabled)
        .bind(site.directory_refresh_interval_seconds).execute(&mut *db).await?;
    if was_blocked
        && site.directory_enabled
        && prior.is_empty()
        && audit::directory_groups(db, id).await?.is_empty()
    {
        crate::people::changes_audience(db, id).await?;
    }
    audit::directory_change(db, id, &prior).await
}

pub(super) async fn block(db: &mut PgConnection, id: Uuid, seq: i64, interval: i32) -> Result<()> {
    let prior = audit::directory_groups(db, id).await?;
    let first = sqlx::query_scalar::<_, bool>(
        "SELECT blocked_at IS NULL FROM entra_users WHERE user_id=$1",
    )
    .bind(id)
    .fetch_one(&mut *db)
    .await?;
    if first {
        auth::invalidate(db, id, "security").await?;
        if prior.is_empty() {
            crate::people::changes_audience(db, id).await?;
        }
        sqlx::query("UPDATE principals SET version=version+1 WHERE id=$1")
            .bind(id)
            .execute(&mut *db)
            .await?;
        auth::suspend_personal(db, id).await?;
        audit(
            db,
            None,
            None,
            "microsoft.directory.blocked",
            &json!({"user_id":id}),
        )
        .await?;
    }
    sqlx::query("DELETE FROM entra_members WHERE user_id=$1")
        .bind(id)
        .execute(&mut *db)
        .await?;
    sqlx::query(
        "UPDATE entra_users SET blocked_at=coalesce(blocked_at,now()),applied_seq=$2,
        observed_at=NULL,valid_until=NULL,observation_source=NULL,groups_complete=false,
        last_attempt_at=now(),next_refresh_at=now()+make_interval(secs=>$3::int),
        refresh_lease_until=NULL,last_error_code='directory_blocked' WHERE user_id=$1",
    )
    .bind(id)
    .bind(seq)
    .bind(interval)
    .execute(&mut *db)
    .await?;
    audit::directory_change(db, id, &prior).await
}

#[derive(sqlx::FromRow)]
struct Job {
    user_id: Uuid,
    object_id: Uuid,
    security_version: i64,
    refresh_seq: i64,
}

struct Batch {
    generation: i64,
    registration: Registration,
    groups: Vec<Uuid>,
    jobs: Vec<Job>,
}

async fn claim(app: &App, startup: bool) -> Result<Option<Batch>> {
    let mut tx = app.pool.begin().await?;
    let site = Site::load(&mut tx, false).await?;
    if !site.directory_enabled || !site.microsoft_enabled || !site.multi_user {
        tx.commit().await?;
        return Ok(None);
    }
    let reg = site.registration(app)?;
    if startup {
        // A second instance must respect another worker's lease or upstream
        // throttling deadline even while scheduling an initial pass.
        sqlx::query(
            "UPDATE entra_users SET next_refresh_at=now()
            WHERE last_error_code IS DISTINCT FROM 'directory_throttled'
            AND (refresh_lease_until IS NULL OR refresh_lease_until<=now())",
        )
        .execute(&mut *tx)
        .await?;
    }
    let jobs=sqlx::query_as::<_,Job>(
        "WITH due AS (
            SELECT e.user_id,u.security_version FROM entra_users e JOIN users u ON e.user_id=u.id
            JOIN principals p ON p.id=e.user_id
            WHERE p.disabled_at IS NULL AND e.tenant_id=$1 AND e.next_refresh_at<=now()
            AND (e.refresh_lease_until IS NULL OR e.refresh_lease_until<=now())
            ORDER BY e.next_refresh_at,e.user_id LIMIT 4 FOR UPDATE OF e SKIP LOCKED
        )
        UPDATE entra_users e SET refresh_lease_until=now()+interval '60 seconds',
            refresh_seq=nextval('observation_seq') FROM due
            WHERE due.user_id=e.user_id RETURNING e.user_id,e.object_id,due.security_version,e.refresh_seq")
        .bind(reg.tenant).fetch_all(&mut *tx).await?;
    let groups = if jobs.is_empty() {
        vec![]
    } else {
        enabled_groups(&mappings(&mut tx).await?)
    };
    tx.commit().await?;
    Ok(Some(Batch {
        registration: reg,
        generation: site.directory_version,
        groups,
        jobs,
    }))
}

async fn apply(
    pool: &PgPool,
    generation: i64,
    job: &Job,
    result: std::result::Result<Person, Failure>,
) -> Result<()> {
    let mut tx = pool.begin().await?;
    let site = Site::load(&mut tx, false).await?;
    let id = job.user_id;
    if site.directory_version != generation || !site.directory_enabled {
        return Ok(());
    }
    let active=sqlx::query_scalar::<_,bool>(
        "SELECT p.disabled_at IS NULL AND u.security_version=$2 FROM users u JOIN principals p ON u.id=p.id
         WHERE u.id=$1 FOR UPDATE OF u,p")
        .bind(id).bind(job.security_version).fetch_optional(&mut *tx).await?.unwrap_or(false);
    if !active {
        return Ok(());
    }
    let current=sqlx::query_scalar::<_,bool>(
        "SELECT blocked_at IS NOT NULL FROM entra_users WHERE user_id=$1 AND object_id=$2
        AND tenant_id=$3 AND refresh_seq=$4 AND applied_seq<$4 AND refresh_lease_until>now() FOR UPDATE")
        .bind(id).bind(job.object_id).bind(site.tenant_id).bind(job.refresh_seq).fetch_optional(&mut *tx).await?;
    let Some(was_blocked) = current else {
        return Ok(());
    };
    match result {
        Ok(Person::Blocked) => {
            block(
                &mut tx,
                id,
                job.refresh_seq,
                site.directory_refresh_interval_seconds,
            )
            .await?
        }
        Ok(Person::Active { name, observation }) => {
            replace(&mut tx, &site, id, job.refresh_seq, &observation).await?;
            if was_blocked {
                // A confirmed conversion to shared ownership may have moved
                // the old root. Leave any suspended private library untouched.
                sqlx::query(
                    "INSERT INTO projects(name,owner_id,shared)
                    VALUES('My pages',$1,false) ON CONFLICT(owner_id) WHERE NOT shared DO NOTHING",
                )
                .bind(id)
                .execute(&mut *tx)
                .await?;
            }
            sqlx::query("UPDATE principals SET display_name=$2,version=version+1 WHERE id=$1 AND (display_name<>$2 OR $3)")
                .bind(id).bind(name).bind(was_blocked).execute(&mut *tx).await?;
            audit(&mut tx,None,None,"microsoft.directory.refreshed",
                &json!({"user_id":id,"groups":observation.memberships.len(),"block_lifted":was_blocked})).await?;
        }
        Err(reason) => {
            let delay = reason.after.map(|t| t.clamp(1, i32::MAX as u64) as i32);
            sqlx::query("UPDATE entra_users SET last_attempt_at=now(),last_error_code=$2,
                next_refresh_at=now()+make_interval(secs=>COALESCE($3::int,
                  CASE WHEN last_error_code=$2 THEN LEAST(900,GREATEST(60,2*EXTRACT(EPOCH FROM next_refresh_at-last_attempt_at)))
                  ELSE 60 END)),refresh_lease_until=NULL,applied_seq=$4 WHERE user_id=$1")
                .bind(id).bind(reason.code).bind(delay).bind(job.refresh_seq).execute(&mut *tx).await?;
            audit(
                &mut tx,
                None,
                None,
                "microsoft.directory.failed",
                &json!({"user_id":id,"code":reason.code}),
            )
            .await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

pub(super) async fn tick(app: &App, startup: bool) -> Result<bool> {
    let Some(batch) = claim(app, startup).await? else {
        return Ok(false);
    };
    let provider = app.microsoft.require()?;
    let immediate = batch.jobs.len() == 4;
    let results = futures_util::future::join_all(batch.jobs.iter().map(|job| async {
        let result = provider
            .person(batch.registration, job.object_id, &batch.groups)
            .await;
        apply(&app.pool, batch.generation, job, result).await
    }))
    .await;
    for r in results {
        r?;
    }
    Ok(immediate)
}

pub fn start_worker(app: App) -> JoinHandle<()> {
    tokio::spawn(async move {
        if app.microsoft.provider.is_none() {
            return;
        }
        // Wait for an explicit settings change with Microsoft off. A slow
        // settings probe also notices another replica enabling the directory.
        let mut startup = true;
        loop {
            let wait = match tick(&app, startup).await {
                Ok(true) => Duration::from_millis(100),
                Ok(false) => Duration::from_secs(15),
                Err(error) => {
                    tracing::warn!(code=%error.code,"Microsoft directory check deferred");
                    Duration::from_secs(30)
                }
            };
            startup = false;
            tokio::select! {
                _=app.microsoft.wake.notified()=>{},
                _=tokio::time::sleep(wait)=>{},
                _=app.pool.close_event()=>break,
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::microsoft::tests::{database, seed};

    #[tokio::test]
    async fn mapped_group_deltas_invalidate_previews_without_exposing_unrelated_memberships() {
        let (pg, app, reg, _) = database().await;
        let related = Uuid::new_v4();
        let private = Uuid::new_v4();
        for group in [related, private] {
            seed(&pg, &app, reg, group, true).await;
        }
        let mut tx = app.pool.begin().await.unwrap();
        let site = Site::load(&mut tx, false).await.unwrap();
        let user = provision(&mut tx, &site, Uuid::new_v4(), "Observer", "invited")
            .await
            .unwrap();
        let owner = auth::create_user(&mut tx, "owner", "Owner", "fixture", false)
            .await
            .unwrap();
        let project: Uuid = sqlx::query_scalar(
            "INSERT INTO projects(name,owner_id,shared) VALUES('Archive',$1,true) RETURNING id",
        )
        .bind(owner)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO project_members(project_id,principal_id,role)
            VALUES($1,$2,'viewer'),($1,$3,'editor')",
        )
        .bind(project)
        .bind(user)
        .bind(related)
        .execute(&mut *tx)
        .await
        .unwrap();
        // A direct grant and a group grant to one project advance the version
        // once. Unchanged observations should not invalidate pending previews.
        for (seq, memberships, expected) in [
            (1, Some(vec![related, private]), 2),
            (2, Some(vec![private, related]), 2),
            (3, None, 3),
            (4, None, 3),
            (5, Some(vec![]), 4),
            (6, None, 5),
        ] {
            if let Some(memberships) = memberships {
                let obs = Observation {
                    at: Timestamp::now(),
                    memberships,
                    error: None,
                };
                replace(&mut tx, &site, user, seq, &obs).await.unwrap();
            } else {
                block(&mut tx, user, seq, 600).await.unwrap();
            }
            let version: i64 =
                sqlx::query_scalar("SELECT access_version FROM projects WHERE id=$1")
                    .bind(project)
                    .fetch_one(&mut *tx)
                    .await
                    .unwrap();
            assert_eq!(version, expected, "observation {seq}");
        }
        let changes: Vec<serde_json::Value> = sqlx::query_scalar(
            "SELECT details FROM audit_events e
            JOIN audit_project_impact i ON i.event_id=e.id WHERE i.project_id=$1 ORDER BY e.id",
        )
        .bind(project)
        .fetch_all(&mut *tx)
        .await
        .unwrap();
        assert_eq!(changes.len(), 2);
        for (change, kind) in changes.iter().zip(["added", "removed"]) {
            assert_eq!(change["target_id"], json!(related));
            assert_eq!(change[kind], json!([{"role":"member","principal_id":user}]));
            assert!(!change.to_string().contains(&private.to_string()));
        }
        let all: i64 =
            sqlx::query_scalar("SELECT count(*) FROM audit_events WHERE event='directory_members'")
                .fetch_one(&mut *tx)
                .await
                .unwrap();
        assert_eq!(all, 4);
    }

    #[tokio::test]
    async fn leases_exclude_other_workers_and_reject_late_observations() {
        let (pg, app, reg, mock) = database().await;
        let group = Uuid::new_v4();
        seed(&pg, &app, reg, group, true).await;
        let object = mock.lock().unwrap().object;
        mock.lock().unwrap().graph_groups = vec![group];
        let mut tx = app.pool.begin().await.unwrap();
        let site = Site::load(&mut tx, false).await.unwrap();
        let id = provision(&mut tx, &site, object, "Invited", "invited")
            .await
            .unwrap();
        tx.commit().await.unwrap();
        let provider = app.microsoft.require().unwrap();

        let batch = claim(&app, true).await.unwrap().unwrap();
        assert_eq!(batch.jobs.len(), 1);
        assert_eq!(batch.jobs[0].user_id, id);
        assert!(claim(&app, true).await.unwrap().unwrap().jobs.is_empty());
        let person = provider.person(reg, object, &batch.groups).await.unwrap();
        // A local disable completed after Graph replied and before persistence.
        sqlx::query("UPDATE principals SET disabled_at=now() WHERE id=$1")
            .bind(id)
            .execute(&app.pool)
            .await
            .unwrap();
        apply(&app.pool, batch.generation, &batch.jobs[0], Ok(person))
            .await
            .unwrap();
        let observed = || {
            sqlx::query_scalar::<_, bool>(
                "SELECT observed_at IS NOT NULL FROM entra_users WHERE user_id=$1",
            )
            .bind(id)
            .fetch_one(&app.pool)
        };
        assert!(!observed().await.unwrap());

        sqlx::query("UPDATE principals SET disabled_at=NULL WHERE id=$1")
            .bind(id)
            .execute(&app.pool)
            .await
            .unwrap();
        sqlx::query("UPDATE entra_users SET refresh_lease_until=now()-interval '1 minute'")
            .execute(&app.pool)
            .await
            .unwrap();
        let retry = claim(&app, false).await.unwrap().unwrap();
        assert!(retry.jobs[0].refresh_seq > batch.jobs[0].refresh_seq);
        let person = provider.person(reg, object, &batch.groups).await.unwrap();
        apply(&app.pool, batch.generation, &batch.jobs[0], Ok(person))
            .await
            .unwrap();
        assert!(!observed().await.unwrap());

        sqlx::query("UPDATE site SET directory_version=directory_version+1")
            .execute(&app.pool)
            .await
            .unwrap();
        let person = provider.person(reg, object, &retry.groups).await.unwrap();
        apply(&app.pool, retry.generation, &retry.jobs[0], Ok(person))
            .await
            .unwrap();
        assert!(!observed().await.unwrap());
        let members: i64 = sqlx::query_scalar("SELECT count(*) FROM entra_members")
            .fetch_one(&app.pool)
            .await
            .unwrap();
        assert_eq!(members, 0);
    }
}
