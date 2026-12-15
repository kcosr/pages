use super::{check_scopes, valid_redirect};
use crate::{Actor, Error, Result, digest, parse, secret};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Registration {
    name: String,
    client_type: String,
    redirect_uri: String,
    scopes: Vec<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Switch {
    client_id: String,
    enabled: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Disconnect {
    id: Uuid,
}

async fn clients(db: &mut PgConnection, id: Option<&str>) -> Result<Vec<Value>> {
    Ok(sqlx::query_scalar("SELECT jsonb_build_object(
        'client_id',oc.client_id,'name',oc.name,'redirect_uri',oc.redirect_uri,
        'client_type',CASE WHEN oc.client_secret_hash IS NULL THEN 'public' ELSE 'confidential' END,
        'scopes',oc.scopes,'enabled',oc.enabled,'connected_count',
        (SELECT count(*) FROM credentials WHERE oauth_client_id=oc.client_id AND revoked_at IS NULL AND expires_at>now()))
        FROM oauth_clients oc WHERE $1::text IS NULL OR client_id=$1 ORDER BY enabled DESC,name,client_id")
        .bind(id).fetch_all(db).await?)
}

pub(super) async fn manage(
    db: &mut PgConnection,
    a: &Actor,
    op: &str,
    input: &Value,
) -> Result<Value> {
    match op {
        "connections" if input == &json!({}) => {
            let items:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object(
                'id',id,'client_id',oauth_client_id,'resource',oauth_resource,'name',label,'scopes',scopes,
                'created_at',issued_at,'expires_at',expires_at,'last_used_at',last_used_at,
                'project_ids',ARRAY(SELECT project_id FROM credential_projects WHERE credential_id=c.id ORDER BY project_id))
                FROM credentials c WHERE user_id=$1 AND kind='oauth' AND revoked_at IS NULL AND expires_at>now()
                ORDER BY issued_at DESC,id")
                .bind(a.user_id).fetch_all(db).await?;
            return Ok(json!({"items":items}));
        }
        "disconnect" => {
            let Disconnect { id } = parse(input)?;
            let client:String=sqlx::query_scalar("UPDATE credentials SET revoked_at=coalesce(revoked_at,now()),revocation_reason='security'
                WHERE id=$1 AND user_id=$2 AND kind='oauth' RETURNING oauth_client_id")
                .bind(id).bind(a.user_id).fetch_one(db).await?;
            return Ok(json!({"id":id,"client_id":client,"revoked":true}));
        }
        _ => a.require_admin()?,
    }
    if op == "oauth_clients" && input == &json!({}) {
        return Ok(json!({"items":clients(db,None).await?}));
    }
    a.require_fresh()?;
    let mut plaintext = None;
    let id = match op {
        "register_client" => {
            let r: Registration = parse(input)?;
            check_scopes(&r.scopes)?;
            let name = r.name.trim();
            if name.is_empty()
                || name.chars().count() > 100
                || name.chars().any(char::is_control)
                || name.eq_ignore_ascii_case("Pages CLI")
            {
                return Err(Error::bad(
                    "Choose a distinct application name of up to 100 characters.",
                ));
            }
            match r.client_type.as_str() {
                "public" => (),
                "confidential" => plaintext = Some(secret()),
                _ => return Err(Error::bad("Choose public or confidential.")),
            }
            valid_redirect(&r.redirect_uri)?;
            let id = Uuid::new_v4().to_string();
            sqlx::query(
                "INSERT INTO oauth_clients(client_id,name,redirect_uri,client_secret_hash,scopes)
                VALUES($1,$2,$3,$4,$5)",
            )
            .bind(&id)
            .bind(name)
            .bind(&r.redirect_uri)
            .bind(plaintext.as_ref().map(|s| digest(s.as_bytes())))
            .bind(r.scopes)
            .execute(&mut *db)
            .await?;
            id
        }
        "set_client" => {
            let Switch { client_id, enabled } = parse(input)?;
            // The global operation fence excludes parallel issuance, refresh
            // and publication while these changes take effect on all nodes.
            sqlx::query(
                "UPDATE oauth_clients SET enabled=$2 WHERE client_id=$1 RETURNING client_id",
            )
            .bind(&client_id)
            .bind(enabled)
            .fetch_one(&mut *db)
            .await?;
            if !enabled {
                sqlx::query("DELETE FROM oauth_requests WHERE client_id=$1")
                    .bind(&client_id)
                    .execute(&mut *db)
                    .await?;
                sqlx::query(
                    "UPDATE credentials SET revoked_at=now(),revocation_reason='security'
                    WHERE oauth_client_id=$1 AND revoked_at IS NULL",
                )
                .bind(&client_id)
                .execute(&mut *db)
                .await?;
            }
            client_id
        }
        _ => return Err(Error::bad("Invalid application request.")),
    };
    let mut result = clients(db, Some(&id))
        .await?
        .pop()
        .ok_or_else(Error::missing)?;
    if let Some(raw) = plaintext {
        result["client_secret"] = json!(raw);
    }
    Ok(result)
}
