use super::{
    Site, callback_url, directory, enabled_groups, mappings,
    provider::{Identity, Person, SessionContext},
    retry_settings,
};
use crate::{App, Error, Result, audit, auth, digest, secret};
use axum::{
    extract::{RawQuery, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Redirect, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;
use serde_json::json;
use sqlx::PgConnection;
use url::Url;
use uuid::Uuid;

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Start {
    return_to: Option<String>,
}
#[derive(Deserialize)]
struct Callback {
    state: String,
    code: Option<String>,
    error: Option<String>,
}

fn return_path(path: &str) -> Result<&str> {
    if path.len() > 1024
        || !path.starts_with('/')
        || path.contains("//")
        || !path
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"/_-".contains(&c))
    {
        return Err(Error::bad("Return to a local Pages path."));
    }
    Ok(path)
}
fn valid_secret(value: &str) -> bool {
    value.len() == 43
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
}
fn binding(headers: &HeaderMap, name: &str) -> Result<String> {
    let mut values = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .flat_map(|h| h.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .filter_map(|(key, value)| (key == name).then_some(value));
    match (values.next(), values.next()) {
        (Some(value), None) if valid_secret(value) => Ok(value.to_owned()),
        _ => Err(Error::unauthorized()),
    }
}
fn cookie_name(state: &str) -> String {
    format!("__Host-pages-flow-{}", &state[..16])
}

fn redirect(target: &str, cookies: &[String]) -> Result<Response> {
    let mut response = Redirect::to(target).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    for cookie in cookies {
        headers.append(
            header::SET_COOKIE,
            HeaderValue::from_str(cookie).map_err(|_| Error::internal())?,
        );
    }
    Ok(response)
}

// Clear provider query strings from the address bar on failed interactive
// sign-in. Never reflect state, provider messages or an unverified return URL.
pub(super) async fn browser_errors(request: Request, next: Next) -> Result<Response> {
    let browser = request
        .headers()
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|s| s.trim().starts_with("text/html")));
    let response = next.run(request).await;
    let status = response.status();
    if browser
        && status != StatusCode::NOT_FOUND
        && (status.is_client_error() || status.is_server_error())
    {
        return redirect("/?auth_error=microsoft", &[]);
    }
    Ok(response)
}

fn context(site: &Site, sequence: i64, state: &str, browser: &str, path: &str) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(&(
        "pages/oidc",
        site.tenant_id,
        site.client_id,
        site.directory_version,
        sequence,
        digest(state.as_bytes()),
        digest(browser.as_bytes()),
        path,
    ))?)
}

pub(super) async fn start(
    State(app): State<App>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> Result<Response> {
    if headers.contains_key(header::AUTHORIZATION) {
        return Err(Error::forbidden());
    }
    let args: Start = serde_urlencoded::from_str(raw.as_deref().unwrap_or_default())
        .map_err(|_| Error::bad("Invalid sign-in request."))?;
    let path = return_path(args.return_to.as_deref().unwrap_or("/"))?;
    let site = Site::load(&mut *app.pool.acquire().await?, false).await?;
    let reg = site.registration(&app)?;
    let provider = app.microsoft.require()?;
    provider.discover(reg, false).await?;
    let state = secret();
    let browser = secret();
    let flow = SessionContext {
        nonce: secret(),
        verifier: secret(),
    };
    let challenge = URL_SAFE_NO_PAD.encode(digest(flow.verifier.as_bytes()));
    let mut endpoint = Url::parse(&reg.authorize()).map_err(|_| Error::internal())?;
    endpoint.query_pairs_mut().extend_pairs([
        ("client_id", reg.client.to_string().as_str()),
        ("redirect_uri", callback_url(&app).as_str()),
        ("response_type", "code"),
        ("response_mode", "query"),
        ("scope", "openid profile"),
        ("state", &state),
        ("nonce", &flow.nonce),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
    ]);
    let mut tx = app.pool.begin().await?;
    let current = Site::load(&mut tx, false).await?;
    if current.directory_revision != site.directory_revision {
        return Err(retry_settings());
    }
    // This lock serializes the count with every insertion across instances.
    sqlx::query("SELECT pg_advisory_xact_lock(170113,1)")
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM oidc_flows WHERE expires_at<=now()")
        .execute(&mut *tx)
        .await?;
    let count =
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM oidc_flows WHERE claimed_at IS NULL")
            .fetch_one(&mut *tx)
            .await?;
    if count >= i64::from(site.max_pending_flows) {
        return Err(Error::new(
            429,
            "sign_in_busy",
            "Too many pending sign-ins. Try again later.",
        ));
    }
    let seq = sqlx::query_scalar::<_, i64>("SELECT nextval('observation_seq')")
        .fetch_one(&mut *tx)
        .await?;
    let sealed = provider.seal(
        &context(&site, seq, &state, &browser, path)?,
        &serde_json::to_vec(&flow)?,
    )?;
    sqlx::query("INSERT INTO oidc_flows(state_hash,browser_hash,sealed_context,directory_version,sequence_no,return_path,expires_at)
        VALUES($1,$2,$3,$4,$5,$6,now()+make_interval(secs=>$7::int))")
        .bind(digest(state.as_bytes())).bind(digest(browser.as_bytes())).bind(sealed)
        .bind(site.directory_version).bind(seq).bind(path).bind(site.flow_ttl_seconds).execute(&mut *tx).await?;
    tx.commit().await?;
    redirect(
        endpoint.as_str(),
        &[format!(
            "{}={browser}; Secure; HttpOnly; SameSite=Lax; Path=/; Max-Age={}",
            cookie_name(&state),
            site.flow_ttl_seconds
        )],
    )
}

pub(super) async fn callback(
    State(app): State<App>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> Result<Response> {
    if headers.contains_key(header::AUTHORIZATION) {
        return Err(Error::forbidden());
    }
    let args: Callback = serde_urlencoded::from_str(
        raw.as_deref()
            .filter(|s| s.len() <= 32768)
            .ok_or_else(Error::unauthorized)?,
    )
    .map_err(|_| Error::unauthorized())?;
    if !valid_secret(&args.state) {
        return Err(Error::unauthorized());
    }
    let cookie = cookie_name(&args.state);
    let browser = binding(&headers, &cookie)?;
    let mut tx = app.pool.begin().await?;
    let site = Site::load(&mut tx, false).await?;
    let reg = site.registration(&app)?;
    let (sealed, seq, path) = sqlx::query_as::<_, (Vec<u8>, i64, String)>(
        "UPDATE oidc_flows SET claimed_at=now() WHERE state_hash=$1 AND browser_hash=$2
         AND expires_at>now() AND claimed_at IS NULL AND directory_version=$3
         RETURNING sealed_context,sequence_no,return_path",
    )
    .bind(digest(args.state.as_bytes()))
    .bind(digest(browser.as_bytes()))
    .bind(site.directory_version)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(Error::unauthorized)?;
    audit(
        &mut tx,
        None,
        None,
        "microsoft.login.claimed",
        &json!({"flow":seq}),
    )
    .await?;
    tx.commit().await?;
    // A provider denial, timeout or failure after this point consumes the flow.
    let outcome = async {
        let code = args
            .code
            .as_deref()
            .filter(|s| !s.is_empty() && s.len() <= 16384 && args.error.is_none())
            .ok_or_else(Error::unauthorized)?;
        let provider = app.microsoft.require()?;
        let plain = provider.open(&context(&site, seq, &args.state, &browser, &path)?, &sealed)?;
        let flow: SessionContext = serde_json::from_slice(&plain)?;
        let identity = provider
            .exchange(
                reg,
                &flow,
                &callback_url(&app),
                code,
                site.directory_enabled,
            )
            .await?;
        complete(&app, &site, seq, identity, auth::cookie(&headers)?).await
    }
    .await;
    match outcome {
        Ok(session) => redirect(
            return_path(&path)?,
            &[
                session,
                format!("{cookie}=; Secure; HttpOnly; SameSite=Lax; Path=/; Max-Age=0"),
            ],
        ),
        Err(error) => {
            audit(
                &mut *app.pool.acquire().await?,
                None,
                None,
                "microsoft.login.refused",
                &json!({"flow":seq,"code":error.code}),
            )
            .await?;
            Err(error)
        }
    }
}

#[derive(sqlx::FromRow)]
struct Account {
    user_id: Uuid,
    disabled: bool,
    blocked: bool,
    security_version: i64,
    sign_in_after_seq: i64,
    confirmed: bool,
    applied_seq: i64,
}

async fn account(
    db: &mut PgConnection,
    site: &Site,
    object: Uuid,
    lock: bool,
) -> Result<Option<Account>> {
    let sql="SELECT e.user_id,p.disabled_at IS NOT NULL AS disabled,e.blocked_at IS NOT NULL AS blocked,
        u.security_version,e.sign_in_after_seq,e.applied_seq,coalesce(e.directory_version=$3 AND e.observation_source='graph'
        AND e.groups_complete,false) AS confirmed FROM entra_users e JOIN users u ON u.id=e.user_id
        JOIN principals p ON p.id=e.user_id WHERE e.tenant_id=$1 AND e.object_id=$2";
    let statement = if lock {
        format!("{sql} FOR UPDATE OF u,p,e")
    } else {
        sql.to_owned()
    };
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(statement))
        .bind(site.tenant_id)
        .bind(object)
        .bind(site.directory_version)
        .fetch_optional(db)
        .await?)
}

async fn complete(
    app: &App,
    original: &Site,
    seq: i64,
    id: Identity,
    old_cookie: Option<&str>,
) -> Result<String> {
    let mut tx = app.pool.begin().await?;
    let site = Site::load(&mut tx, false).await?;
    if site.directory_version != original.directory_version {
        return Err(retry_settings());
    }
    let previous = account(&mut tx, &site, id.object, false).await?;
    if previous
        .as_ref()
        .is_some_and(|u| u.disabled || u.blocked || seq <= u.sign_in_after_seq)
    {
        return Err(Error::forbidden());
    }
    if previous.is_none() && !site.jit_provisioning {
        return Err(Error::forbidden());
    }
    let groups = mappings(&mut tx).await?;
    tx.commit().await?;
    let (name, observation, blocked) =
        if site.directory_enabled && !previous.as_ref().is_some_and(|u| u.confirmed) {
            let reg = site.registration(app)?;
            match app
                .microsoft
                .require()?
                .person(reg, id.object, &enabled_groups(&groups))
                .await?
            {
                Person::Blocked => (id.name, None, true),
                Person::Active { name, observation } => (name, Some(observation), false),
            }
        } else {
            (id.name, id.claims, false)
        };
    let mut tx = app.pool.begin().await?;
    let current = Site::load(&mut tx, false).await?;
    if current.directory_version != site.directory_version {
        return Err(retry_settings());
    }
    // Serializing creation per immutable subject prevents two first sign-ins
    // from allocating separate people or personal projects.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,8389))")
        .bind(id.object.to_string())
        .execute(&mut *tx)
        .await?;
    let row = account(&mut tx, &current, id.object, true).await?;
    let user = if let Some(existing) = row {
        if existing.disabled
            || existing.blocked
            || seq <= existing.sign_in_after_seq
            || previous.as_ref().is_some_and(|p| {
                p.security_version != existing.security_version || p.user_id != existing.user_id
            })
            || ((observation.is_some() || blocked) && seq <= existing.applied_seq)
        {
            return Err(Error::forbidden());
        }
        if blocked {
            directory::block(
                &mut tx,
                existing.user_id,
                seq,
                current.directory_refresh_interval_seconds,
            )
            .await?;
            tx.commit().await?;
            return Err(Error::forbidden());
        }
        existing.user_id
    } else {
        let proof = observation.as_ref().ok_or_else(Error::forbidden)?;
        if blocked
            || previous.is_some()
            || !current.jit_provisioning
            || proof.error.is_some()
            || !groups
                .iter()
                .any(|g| g.enabled && g.allow_sign_in && proof.memberships.contains(&g.object_id))
            || (!current.directory_enabled
                && directory::deadline(proof.at, current.external_membership_ttl_seconds)
                    .is_some_and(|v| v <= jiff::Timestamp::now()))
        {
            return Err(Error::forbidden());
        }
        directory::provision(&mut tx, &current, id.object, &name, "mapped").await?
    };
    if let Some(obs) = observation {
        directory::replace(&mut tx, &current, user, seq, &obs).await?;
        if obs.error == Some("groups_invalid") {
            tx.commit().await?;
            return Err(Error::forbidden());
        }
    }
    let admitted = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM effective_principals($1) WHERE id=$1)",
    )
    .bind(user)
    .fetch_one(&mut *tx)
    .await?;
    if !admitted {
        // Persist lost admission, even though the sign-in itself is denied.
        tx.commit().await?;
        return Err(Error::forbidden());
    }
    if let Some(old) = old_cookie {
        sqlx::query("UPDATE credentials SET revoked_at=now(),revocation_reason='sign_out' WHERE kind='session' AND secret_hash=$1 AND revoked_at IS NULL")
            .bind(digest(old.as_bytes())).execute(&mut *tx).await?;
    }
    let session = auth::issue_session(&mut tx, user).await?;
    audit(
        &mut tx,
        None,
        None,
        "microsoft.login.succeeded",
        &json!({"user_id":user,"flow":seq,"source":current.source()}),
    )
    .await?;
    tx.commit().await?;
    Ok(session)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::microsoft::{
        Observation,
        tests::{database, seed},
    };

    #[tokio::test]
    async fn overlapping_first_sign_ins_create_one_person_and_refuse_stale_evidence() {
        let (pg, app, reg, mock) = database().await;
        let group = Uuid::new_v4();
        seed(&pg, &app, reg, group, false).await;
        let site = Site::load(&mut app.pool.acquire().await.unwrap(), false)
            .await
            .unwrap();
        let object = mock.lock().unwrap().object;
        let identity = |memberships| Identity {
            object,
            name: "Simultaneous login".into(),
            claims: Some(Observation {
                at: jiff::Timestamp::now(),
                memberships,
                error: None,
            }),
        };
        let (older, newer): (i64, i64) =
            sqlx::query_as("SELECT nextval('observation_seq'), nextval('observation_seq')")
                .fetch_one(&app.pool)
                .await
                .unwrap();
        let (first, second) = tokio::join!(
            complete(&app, &site, older, identity(vec![group]), None),
            complete(&app, &site, newer, identity(vec![group]), None),
        );
        assert!(second.is_ok());
        if let Err(e) = first {
            assert_eq!(e.code, Error::forbidden().code);
        }
        assert!(
            complete(&app, &site, older, identity(vec![]), None)
                .await
                .is_err()
        );
        let counts: (i64, i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM users), (SELECT count(*) FROM projects),
                    (SELECT count(*) FROM entra_members), (SELECT applied_seq FROM entra_users)",
        )
        .fetch_one(&app.pool)
        .await
        .unwrap();
        assert_eq!(counts, (1, 1, 1, newer));
    }
}
