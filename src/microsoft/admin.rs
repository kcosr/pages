use super::{
    Mapping, Site, callback_url, directory, enabled_groups, mappings,
    provider::{Person, Registration},
    retry_settings, safe_name,
};
use crate::{Actor, App, Error, Result, audit, auth};
use axum::{Json, body::Bytes, extract::State, http::HeaderMap};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    enabled: bool,
    directory_enabled: bool,
    jit_provisioning: bool,
    external_membership_ttl: String,
    directory_refresh_interval: String,
    flow_ttl: String,
    max_pending_flows: i32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Update {
    version: i64,
    tenant_id: Option<Uuid>,
    client_id: Option<Uuid>,
    settings: Settings,
    groups: Vec<Mapping>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Setup {
    tenant_id: Uuid,
    client_id: Uuid,
    directory_enabled: bool,
    object_id: Option<Uuid>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Invitation {
    object_id: Uuid,
    display_name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Refresh {
    user_id: Uuid,
}

fn duration(s: &str, min: i32, max: i32) -> Result<i32> {
    let bad = || Error::bad("Use a whole duration within the allowed range with s, m, h or d.");
    if s.len() < 2 || s.len() > 12 || !s.is_ascii() {
        return Err(bad());
    }
    let (number, unit) = s.split_at(s.len() - 1);
    if !number.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad());
    }
    let factor = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86400,
        _ => return Err(bad()),
    };
    number
        .parse::<i32>()
        .ok()
        .and_then(|n| n.checked_mul(factor))
        .filter(|n| (min..=max).contains(n))
        .ok_or_else(bad)
}
fn pretty(n: i32) -> String {
    if n % 3600 == 0 {
        format!("{}h", n / 3600)
    } else if n % 60 == 0 {
        format!("{}m", n / 60)
    } else {
        format!("{n}s")
    }
}

async fn snapshot(app: &App, db: &mut PgConnection, site: &Site) -> Result<Json<Value>> {
    let groups = mappings(db).await?;
    let users=sqlx::query_scalar::<_,Value>(
        "SELECT jsonb_build_object('user_id',e.user_id,'object_id',e.object_id,'display_name',p.display_name,
            'admission',e.admission,'blocked_at',e.blocked_at,'source',e.observation_source,
            'observed_at',e.observed_at,'valid_until',e.valid_until,'next_refresh_at',e.next_refresh_at,
            'last_attempt_at',e.last_attempt_at,'last_error_code',e.last_error_code,
            'stale',e.last_error_code IS NOT NULL OR NOT e.groups_complete OR e.directory_version<>$1
                 OR coalesce(e.valid_until<=now(),false) OR coalesce(e.next_refresh_at<now(),false))
         FROM entra_users e JOIN principals p ON e.user_id=p.id ORDER BY p.display_name,e.user_id")
         .bind(site.directory_version).fetch_all(db).await?;
    Ok(Json(
        json!({"version":site.directory_revision,"tenant_id":site.tenant_id,"client_id":site.client_id,
        "source":site.source(),"configured":app.microsoft.provider.is_some(),"settings":{
            "enabled":site.microsoft_enabled,"directory_enabled":site.directory_enabled,"jit_provisioning":site.jit_provisioning,
            "external_membership_ttl":site.external_membership_ttl_seconds.map(pretty).unwrap_or_else(||"never".into()),
            "directory_refresh_interval":pretty(site.directory_refresh_interval_seconds),
            "flow_ttl":pretty(site.flow_ttl_seconds),"max_pending_flows":site.max_pending_flows
         },"groups":groups,"users":users}),
    ))
}

// Call only after taking the site lock. Logout, disablement and credential
// rotation cannot revoke this operation halfway through its final write.
async fn recheck(db: &mut PgConnection, actor: &Actor) -> Result<()> {
    sqlx::query("SELECT u.id FROM users u JOIN principals p ON u.id=p.id JOIN credentials c ON c.user_id=u.id
        WHERE c.id=$1 AND u.id=$2 FOR SHARE OF u,p,c")
        .bind(actor.credential_id).bind(actor.user_id).fetch_one(&mut *db).await?;
    auth::recheck(db, actor).await
}

async fn verify(app: &App, reg: Registration, graph: bool, groups: &[Uuid]) -> Result<()> {
    if !app.config.management_origin.starts_with("https://")
        || reg.tenant.is_nil()
        || reg.client.is_nil()
    {
        return Err(Error::bad(
            "Set an HTTPS management origin, tenant ID and client ID.",
        ));
    }
    let provider = app.microsoft.require()?;
    provider.discover(reg, true).await?;
    if graph {
        provider.check_directory(reg, groups).await?;
    }
    Ok(())
}

pub(super) async fn test(
    State(app): State<App>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>> {
    let actor = auth::admin(&app, &headers, true).await?;
    let setup: Setup = crate::parse(&crate::contracts::parse_json(&body)?)?;
    let reg = Registration {
        tenant: setup.tenant_id,
        client: setup.client_id,
    };
    let mut tx = app.pool.begin().await?;
    let site = Site::load(&mut tx, false).await?;
    recheck(&mut tx, &actor).await?;
    if site.tenant_id.is_some_and(|id| id != reg.tenant) {
        return Err(Error::bad("The installation tenant is pinned."));
    }
    let groups = enabled_groups(&mappings(&mut tx).await?);
    audit(
        &mut tx,
        Some(&actor),
        None,
        "microsoft.setup.check",
        &json!({"graph":setup.directory_enabled}),
    )
    .await?;
    tx.commit().await?;
    verify(&app, reg, setup.directory_enabled, &groups).await?;
    let matched = match (setup.directory_enabled, setup.object_id) {
        (true, Some(id)) => match app.microsoft.require()?.person(reg, id, &groups).await? {
            Person::Blocked => {
                return Err(Error::bad(
                    "Verify that this Microsoft account exists and is enabled.",
                ));
            }
            Person::Active { observation, .. } => observation.memberships,
        },
        _ => vec![],
    };
    Ok(Json(
        json!({"ok":true,"callback":callback_url(&app),"matched_groups":matched}),
    ))
}

fn consistent(update: &Update, site: &Site, old: &[Mapping]) -> Result<()> {
    if update.version != site.directory_revision {
        return Err(retry_settings());
    }
    if site.tenant_id.is_some() && site.tenant_id != update.tenant_id {
        return Err(Error::bad("The installation tenant is pinned."));
    }
    if old
        .iter()
        .any(|g| !update.groups.iter().any(|n| n.object_id == g.object_id))
    {
        return Err(Error::bad(
            "Disable a Microsoft group to preserve its history.",
        ));
    }
    Ok(())
}

async fn update_groups(db: &mut PgConnection, old: &[Mapping], update: &Update) -> Result<()> {
    for group in &update.groups {
        if let Some(prev) = old.iter().find(|g| g.object_id == group.object_id) {
            if prev == group {
                continue;
            }
            let id = sqlx::query_scalar::<_, Uuid>(
                "UPDATE entra_groups SET allow_sign_in=$2 WHERE object_id=$1 RETURNING group_id",
            )
            .bind(group.object_id)
            .bind(group.allow_sign_in)
            .fetch_one(&mut *db)
            .await?;
            sqlx::query("UPDATE groups SET version=version+1 WHERE id=$1")
                .bind(id)
                .execute(&mut *db)
                .await?;
            sqlx::query(
                "UPDATE principals SET display_name=$2,disabled_at=CASE WHEN NOT $3 THEN now() END,
                version=version+1 WHERE id=$1",
            )
            .bind(id)
            .bind(&group.display_name)
            .bind(group.enabled)
            .execute(&mut *db)
            .await?;
        } else {
            let id=sqlx::query_scalar::<_,Uuid>(
                "INSERT INTO principals(kind,display_name,disabled_at) VALUES('group',$1,CASE WHEN NOT $2 THEN now() END) RETURNING id")
                .bind(&group.display_name).bind(group.enabled).fetch_one(&mut *db).await?;
            sqlx::query("INSERT INTO groups(id,source) VALUES($1,'entra')")
                .bind(id)
                .execute(&mut *db)
                .await?;
            sqlx::query("INSERT INTO entra_groups(group_id,tenant_id,object_id,allow_sign_in) VALUES($1,$2,$3,$4)")
                .bind(id).bind(update.tenant_id).bind(group.object_id).bind(group.allow_sign_in).execute(&mut *db).await?;
        }
    }
    Ok(())
}

// Provider I/O precedes the common authenticated write transaction. Only the
// revision checked here may consume the completed provider observation.
pub(crate) struct Prepared(Action);
enum Action {
    Read,
    Save(Box<VerifiedUpdate>),
    Invite {
        object_id: Uuid,
        revision: i64,
        name: String,
        seq: i64,
        observation: Option<super::Observation>,
    },
    Refresh(Uuid),
}
struct VerifiedUpdate {
    update: Update,
    key_hash: Option<Vec<u8>>,
    client_changed: bool,
    interval: i32,
    ttl: Option<i32>,
    flow: i32,
}
pub(crate) async fn prepare(app: &App, op: &str, input: &Value) -> Result<Prepared> {
    let mut fields = input.clone();
    if let Some(m) = fields.as_object_mut() {
        m.remove("operation_id");
    }
    let action = match op {
        "directory" if input == &json!({}) => Action::Read,
        "set_directory" => {
            Action::Save(Box::new(verify_update(app, crate::parse(&fields)?).await?))
        }
        "invite" => invite(app, crate::parse(&fields)?).await?,
        "refresh" => Action::Refresh(crate::parse::<Refresh>(&fields)?.user_id),
        _ => return Err(Error::bad("Unknown directory operation or fields.")),
    };
    Ok(Prepared(action))
}
pub(crate) async fn run(app: &App, db: &mut PgConnection, prepared: Prepared) -> Result<Value> {
    match prepared.0 {
        Action::Read => {
            let site = Site::load(db, false).await?;
            Ok(snapshot(app, db, &site).await?.0)
        }
        Action::Save(update) => save(db, *update).await,
        Action::Invite {
            object_id,
            revision,
            name,
            seq,
            observation,
        } => {
            let current = Site::load(db, true).await?;

            if current.directory_revision != revision {
                return Err(retry_settings());
            }
            let user_id = directory::provision(db, &current, object_id, &name, "invited").await?;
            if let Some(obs) = observation {
                directory::replace(db, &current, user_id, seq, &obs).await?;
            }

            Ok(json!({"user_id":user_id}))
        }
        Action::Refresh(user_id) => {
            let site = Site::load(db, false).await?;

            if !site.directory_enabled {
                return Err(Error::bad("Manual refresh requires Microsoft Graph."));
            }
            site.registration(app)?;
            let result = sqlx::query(
                "UPDATE entra_users e SET next_refresh_at=now() FROM principals p
        WHERE e.user_id=$1 AND p.id=e.user_id AND p.disabled_at IS NULL AND
        (last_error_code IS DISTINCT FROM 'directory_throttled' OR next_refresh_at<=now())",
            )
            .bind(user_id)
            .execute(&mut *db)
            .await?;
            if result.rows_affected() != 1 {
                return Err(Error::conflict(
                    "refresh_unavailable",
                    "Check the user status and retry schedule.",
                ));
            }

            Ok(json!({"queued":true,"user_id":user_id}))
        }
    }
}
async fn verify_update(app: &App, mut update: Update) -> Result<VerifiedUpdate> {
    let settings = &update.settings;
    if settings.directory_enabled && !settings.enabled {
        return Err(Error::bad("Enable Microsoft sign-in before Graph."));
    }
    if !(100..=100000).contains(&settings.max_pending_flows) {
        return Err(Error::bad(
            "Set the pending flow limit between 100 and 100,000.",
        ));
    }
    let ttl = if settings.external_membership_ttl == "never" {
        None
    } else {
        Some(duration(&settings.external_membership_ttl, 900, 86400)?)
    };
    let interval = duration(&settings.directory_refresh_interval, 300, 86400)?;
    let flow = duration(&settings.flow_ttl, 120, 900)?;
    if update.tenant_id.is_some() != update.client_id.is_some()
        || update.tenant_id.is_some_and(|id| id.is_nil())
        || update.client_id.is_some_and(|id| id.is_nil())
        || (settings.enabled || !update.groups.is_empty()) && update.tenant_id.is_none()
    {
        return Err(Error::bad("Supply valid tenant and client IDs together."));
    }
    update.groups.sort_by_key(|g| g.object_id);
    if update.groups.len() > 200
        || update
            .groups
            .windows(2)
            .any(|pair| pair[0].object_id == pair[1].object_id)
        || update
            .groups
            .iter()
            .any(|g| g.object_id.is_nil() || !safe_name(&g.display_name))
    {
        return Err(Error::bad(
            "Supply at most 200 distinct, named Microsoft security groups.",
        ));
    }
    let mut preliminary = app.pool.acquire().await?;
    let initial = Site::load(&mut preliminary, false).await?;
    let existing = mappings(&mut preliminary).await?;
    consistent(&update, &initial, &existing)?;
    drop(preliminary);
    // A local administrator can immediately disable a user, mapping or service
    // during an outage. Verify new grants and provider changes before commit.
    let key_hash = app
        .microsoft
        .provider
        .as_ref()
        .map(|v| v.fingerprint.clone());
    let client_changed =
        initial.client_id != update.client_id || initial.directory_key_hash != key_hash;
    let enabling = settings.enabled && !initial.microsoft_enabled;
    let mapping_added = update.groups.iter().any(|g| {
        g.enabled
            && !existing
                .iter()
                .any(|old| old.enabled && old.object_id == g.object_id)
    });
    let graph_added = settings.directory_enabled && (!initial.directory_enabled || mapping_added);
    if settings.enabled && (enabling || client_changed || graph_added) {
        let reg = Registration {
            tenant: update.tenant_id.ok_or_else(Error::internal)?,
            client: update.client_id.ok_or_else(Error::internal)?,
        };
        verify(
            app,
            reg,
            settings.directory_enabled,
            &enabled_groups(&update.groups),
        )
        .await?;
    }

    Ok(VerifiedUpdate {
        update,
        key_hash,
        client_changed,
        interval,
        ttl,
        flow,
    })
}

async fn save(db: &mut PgConnection, verified: VerifiedUpdate) -> Result<Value> {
    let VerifiedUpdate {
        update,
        key_hash,
        client_changed,
        interval,
        ttl,
        flow,
    } = verified;
    let settings = &update.settings;
    let site = Site::load(db, true).await?;

    if settings.enabled
        && !sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(
        SELECT FROM users u JOIN principals p ON u.id=p.id
        WHERE u.administrator AND u.local_login IS NOT NULL AND p.disabled_at IS NULL
        AND NOT EXISTS(SELECT FROM entra_users e WHERE e.user_id=u.id))",
        )
        .fetch_one(&mut *db)
        .await?
    {
        return Err(Error::bad(
            "Keep an enabled local recovery administrator before enabling Microsoft.",
        ));
    }
    let old = mappings(db).await?;
    consistent(&update, &site, &old)?;
    let changed = old != update.groups
        || client_changed
        || site.tenant_id != update.tenant_id
        || site.microsoft_enabled != settings.enabled
        || site.directory_enabled != settings.directory_enabled;
    let next:Site=sqlx::query_as("UPDATE site SET tenant_id=$1,client_id=$2,microsoft_enabled=$3,directory_enabled=$4,
        jit_provisioning=$5,external_membership_ttl_seconds=$6,directory_refresh_interval_seconds=$7,
        flow_ttl_seconds=$8,max_pending_flows=$9,directory_key_hash=$10,
        directory_version=directory_version+($11::bool)::int,directory_revision=directory_revision+1,
        access_version=access_version+1 RETURNING *")
        .bind(update.tenant_id).bind(update.client_id).bind(settings.enabled).bind(settings.directory_enabled)
        .bind(settings.jit_provisioning).bind(ttl).bind(interval).bind(flow).bind(settings.max_pending_flows)
        .bind(key_hash).bind(changed).fetch_one(&mut *db).await?;
    // Acquire affected identities before any of their credentials and group rows.
    // The exclusive site lock fences sign-ins, new sessions and other settings writers.
    let affected = if changed {
        let ids=sqlx::query_scalar::<_,Uuid>(
            "SELECT u.id FROM users u JOIN entra_users e ON e.user_id=u.id ORDER BY u.id FOR UPDATE OF u")
            .fetch_all(&mut *db).await?;
        sqlx::query("SELECT id FROM credentials WHERE user_id=ANY($1) AND revoked_at IS NULL ORDER BY id FOR UPDATE")
            .bind(&ids).fetch_all(&mut *db).await?;
        ids
    } else {
        vec![]
    };
    update_groups(db, &old, &update).await?;
    if changed {
        sqlx::query("DELETE FROM oidc_flows")
            .execute(&mut *db)
            .await?;
        for &user in &affected {
            let prior = crate::audit::directory_groups(db, user).await?;
            sqlx::query("DELETE FROM entra_members WHERE user_id=$1")
                .bind(user)
                .execute(&mut *db)
                .await?;
            crate::audit::directory_change(db, user, &prior).await?;
        }
        sqlx::query(
            "UPDATE entra_users SET directory_version=$1,observation_source=NULL,observed_at=NULL,
            groups_complete=false,valid_until=NULL,last_attempt_at=NULL,last_error_code=NULL,
            refresh_lease_until=NULL,next_refresh_at=CASE WHEN $2 THEN now() END",
        )
        .bind(next.directory_version)
        .bind(settings.directory_enabled)
        .execute(&mut *db)
        .await?;
    } else {
        if ttl != site.external_membership_ttl_seconds
            && let Some(seconds) = ttl
        {
            sqlx::query("UPDATE entra_users SET valid_until=least(valid_until,observed_at+make_interval(secs=>$1::int))
                WHERE observation_source='claims' AND groups_complete")
                .bind(seconds).execute(&mut *db).await?;
        }
        if settings.directory_enabled && interval != site.directory_refresh_interval_seconds {
            sqlx::query("UPDATE entra_users SET next_refresh_at=coalesce(last_attempt_at+make_interval(secs=>$1::int),now())
                WHERE last_error_code IS DISTINCT FROM 'directory_throttled'")
                .bind(interval).execute(&mut *db).await?;
        }
    }
    if site.microsoft_enabled && (!settings.enabled || client_changed) {
        for user in affected {
            auth::invalidate(db, user, "security").await?;
        }
    }
    Ok(
        json!({"version":next.directory_revision, "source":next.source(),"group_count":update.groups.len(),
        "generation_changed":changed,"membership_ttl":settings.external_membership_ttl,"interval":settings.directory_refresh_interval}),
    )
}

async fn invite(app: &App, data: Invitation) -> Result<Action> {
    if !safe_name(&data.display_name) || data.object_id.is_nil() {
        return Err(Error::bad(
            "Provide a display name and Microsoft user object ID.",
        ));
    }
    let mut tx = app.pool.begin().await?;
    let site = Site::load(&mut tx, false).await?;
    let reg = site.registration(app)?;
    let groups = enabled_groups(&mappings(&mut tx).await?);
    let seq = sqlx::query_scalar::<_, i64>("SELECT nextval('observation_seq')")
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    let (name, observation) = if site.directory_enabled {
        match app
            .microsoft
            .require()?
            .person(reg, data.object_id, &groups)
            .await?
        {
            Person::Blocked => return Err(Error::bad("This Microsoft account is unavailable.")),
            Person::Active { name, observation } => (name, Some(observation)),
        }
    } else {
        (data.display_name, None)
    };

    Ok(Action::Invite {
        object_id: data.object_id,
        revision: site.directory_revision,
        name,
        seq,
        observation,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strict_duration_bounds() {
        for (v, lo, hi, n) in [
            ("15m", 900, 86400, 900),
            ("24h", 900, 86400, 86400),
            ("5m", 300, 86400, 300),
            ("1d", 300, 86400, 86400),
            ("2m", 120, 900, 120),
            ("900s", 120, 900, 900),
        ] {
            assert_eq!(duration(v, lo, hi).unwrap(), n);
        }
        for s in [
            "",
            "never",
            "15",
            " 15m",
            "2h5m",
            "1.5h",
            "899s",
            "86401s",
            "365d",
            "+1h",
            "二h",
            "4294967296s",
        ] {
            assert!(duration(s, 900, 86400).is_err(), "{s}");
        }
    }
}
