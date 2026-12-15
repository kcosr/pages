use crate::{Actor, Error, Result, Role, auth, digest, library, parse, secret};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Token {
    label: String,
    kind: Option<String>,
    ingress: String,
    scopes: Vec<String>,
    project_ids: Vec<Uuid>,
    expires_days: Option<i32>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Revoke {
    token_id: Uuid,
    security: Option<bool>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    policy_version: i64,
    review_new: bool,
    review_updates: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    access_version: i64,
    index_text: bool,
    allow_empty_trash: bool,
    public_links: bool,
    direct_agents: bool,
}

async fn token(db: &mut PgConnection, a: &Actor, t: Token) -> Result<Value> {
    let days = t.expires_days.unwrap_or(7);
    let kind = t.kind.as_deref().unwrap_or("agent");
    if !(1..=90).contains(&days)
        || t.label.trim().is_empty()
        || t.label.chars().count() > 100
        || t.project_ids.len() > 100
        || !matches!(t.ingress.as_str(), "broker" | "direct")
        || !matches!(kind, "agent" | "discovery")
    {
        return Err(Error::bad(
            "Choose a token name, ingress and a 1–90 day lifetime.",
        ));
    }
    if t.ingress == "direct"
        && !sqlx::query_scalar::<_, bool>("SELECT direct_agents FROM site")
            .fetch_one(&mut *db)
            .await?
    {
        return Err(Error::forbidden());
    }
    if kind == "discovery" {
        a.require_admin()?;
        if t.ingress != "broker" || !t.project_ids.is_empty() || !t.scopes.is_empty() {
            return Err(Error::bad(
                "Discovery only permits catalog access through Broker.",
            ));
        }
    } else {
        if t.scopes.is_empty()
            || t.project_ids.is_empty()
            || !a.multi_user && t.project_ids.len() != 1
        {
            return Err(Error::bad(
                "Choose at least one permitted project and scope.",
            ));
        }
        let mut ids = t.project_ids.clone();
        ids.sort_unstable();
        ids.dedup();
        if ids.len() != t.project_ids.len() {
            return Err(Error::bad("Duplicate project."));
        }
        for id in ids {
            sqlx::query("SELECT id FROM projects WHERE id=$1 FOR SHARE")
                .bind(id)
                .fetch_one(&mut *db)
                .await?;
            // Explicit sharing may permit a folder without granting root access.
            let root = library::role(db, a, id, None).await?;
            if root==Role::None && !sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT FROM item_grants g JOIN items i ON i.id=g.item_id WHERE i.project_id=$1 AND g.principal_id IN(SELECT id FROM effective_principals($2)) AND item_role($2,$1,i.id)>0)").bind(id).bind(a.user_id).fetch_one(&mut *db).await?{return Err(Error::missing())}
        }
    }
    let raw = secret();
    let id:Uuid=sqlx::query_scalar("INSERT INTO credentials(user_id,kind,ingress,label,secret_hash,scopes,security_version,expires_at)
        SELECT id,$2::credential_kind,$3,$4,$5,$6,security_version,now()+$7::int*interval '1 day' FROM users WHERE id=$1 RETURNING id")
        .bind(a.user_id).bind(kind).bind(t.ingress).bind(t.label.trim()).bind(digest(raw.as_bytes())).bind(t.scopes).bind(days).fetch_one(&mut *db).await?;
    sqlx::query(
        "INSERT INTO credential_projects(credential_id,project_id) SELECT $1, unnest($2::uuid[])",
    )
    .bind(id)
    .bind(t.project_ids)
    .execute(db)
    .await?;
    Ok(json!({"id":id,"secret":raw}))
}

pub async fn run(
    db: &mut PgConnection,
    a: &Actor,
    op: &str,
    input: &Value,
    verifier: Option<&str>,
) -> Result<Value> {
    a.require_session()?;
    match op {
        "password" => {
            if input != &json!({}) {
                return Err(Error::bad("Unexpected password field."));
            }
            sqlx::query("UPDATE users SET password_hash=$2 WHERE id=$1 AND password_hash IS NOT NULL RETURNING id")
                .bind(a.user_id).bind(verifier.ok_or_else(Error::forbidden)?).fetch_one(&mut *db).await?;
            auth::invalidate(db, a.user_id, "rotation").await?;
            return Ok(json!({"changed":true}));
        }
        "storage_usage" => {
            if input != &json!({}) {
                return Err(Error::bad("Unexpected storage filter."));
            }
            let owned:Vec<Value>=sqlx::query_scalar(
                "SELECT jsonb_build_object('id',j.id,'name',j.name,'bytes',coalesce(sum(octet_length(b.bytes)),0))
                 FROM projects j LEFT JOIN items i ON j.id=i.project_id
                 LEFT JOIN packages p ON p.page_id=i.id LEFT JOIN package_files f ON f.package_id=p.id
                 LEFT JOIN blobs b ON b.digest=f.digest
                 WHERE j.owner_id=$1 AND j.suspended_at IS NULL GROUP BY j.id ORDER BY j.name,j.id")
                 .bind(a.user_id).fetch_all(&mut *db).await?;
            let (reserved, open): (i64, i64) = sqlx::query_as(
                "SELECT coalesce(sum(total_bytes),0)::bigint,count(*)
                FROM uploads WHERE user_id=$1 AND consumed_by IS NULL AND expires_at>now()",
            )
            .bind(a.user_id)
            .fetch_one(db)
            .await?;
            return Ok(
                json!({"projects":owned,"project_limit":crate::publishing::RETAINED_LIMIT,
                "reserved_bytes":reserved,"upload_count":open,"upload_limit":crate::publishing::MAX_OUTSTANDING,
                "upload_slots":crate::publishing::MAX_HANDLES}),
            );
        }
        "tokens" => {
            if input != &json!({}) {
                return Err(Error::bad("Unexpected token filter."));
            }
            let items:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',id,'label',label,'kind',kind,'ingress',ingress,'scopes',scopes,
                'issued_at',issued_at,'last_used_at',last_used_at,'expires_at',expires_at,'revoked_at',revoked_at,
                'project_ids',ARRAY(SELECT project_id FROM credential_projects WHERE credential_id=c.id))
                FROM credentials c WHERE user_id=$1 AND kind<>'session' ORDER BY issued_at DESC LIMIT 250")
                .bind(a.user_id).fetch_all(db).await?;
            return Ok(json!({"items":items}));
        }
        "create_token" => return token(db, a, parse(input)?).await,
        "revoke_token" => {
            let req: Revoke = parse(input)?;
            sqlx::query("UPDATE credentials SET revoked_at=coalesce(revoked_at,now()),
                revocation_reason=CASE WHEN revocation_reason='security' OR $3 THEN 'security' ELSE 'rotation' END
                WHERE id=$1 AND user_id=$2 AND kind<>'session' RETURNING id")
                .bind(req.token_id).bind(a.user_id).bind(req.security.unwrap_or(false)).fetch_one(db).await?;
            return Ok(json!({"id":req.token_id,"revoked":true}));
        }
        "audit" | "project_audit" => return crate::audit::feed(db, a, op, input).await,
        _ => a.require_admin()?,
    }
    match op {
        "publishing_policy" | "set_publishing_policy" => {
            if op == "set_publishing_policy" {
                let p: Policy = parse(input)?;
                let updated=sqlx::query("UPDATE site SET review_new=$1,review_updates=$2,policy_version=policy_version+1 WHERE policy_version=$3")
                  .bind(p.review_new).bind(p.review_updates).bind(p.policy_version).execute(&mut *db).await?.rows_affected();
                if updated == 0 {
                    return Err(stale());
                }
            } else if input != &json!({}) {
                return Err(Error::bad("Unexpected policy filter."));
            }
            Ok(sqlx::query_scalar("SELECT jsonb_build_object('policy_version',policy_version,'review_new',review_new,'review_updates',review_updates) FROM site").fetch_one(db).await?)
        }
        "settings" | "set_settings" => {
            if op == "set_settings" {
                let s: Settings = parse(input)?;
                a.require_fresh()?;
                let updated=sqlx::query("UPDATE site SET index_generation=index_generation+(index_text<>$2)::int,
                      access_version=access_version+1,index_text=$2,public_links=$3,direct_agents=$4,allow_empty_trash=$5 WHERE access_version=$1")
                    .bind(s.access_version).bind(s.index_text).bind(s.public_links).bind(s.direct_agents).bind(s.allow_empty_trash)
                    .execute(&mut *db).await?.rows_affected();
                if updated == 0 {
                    return Err(stale());
                }
                if !s.index_text {
                    sqlx::query("DELETE FROM page_text_errors")
                        .execute(&mut *db)
                        .await?;
                    sqlx::query("DELETE FROM page_text")
                        .execute(&mut *db)
                        .await?;
                }
                if !s.public_links {
                    sqlx::query("UPDATE projects SET access_version=access_version+1 WHERE id IN (SELECT i.project_id FROM share_links l JOIN items i ON i.id=l.page_id WHERE NOT restricted AND revoked_at IS NULL)").execute(&mut *db).await?;
                    sqlx::query("DELETE FROM view_tickets WHERE link_restricted=false")
                        .execute(&mut *db)
                        .await?;
                    sqlx::query("UPDATE share_links SET revoked_at=now() WHERE NOT restricted AND revoked_at IS NULL").execute(&mut *db).await?;
                }
            } else if input != &json!({}) {
                return Err(Error::bad("Unexpected settings filter."));
            }
            Ok(sqlx::query_scalar("SELECT jsonb_build_object('access_version',access_version,'index_text',index_text,
                'allow_empty_trash',allow_empty_trash,'public_links',public_links,'direct_agents',direct_agents,
                'active_public_links',(SELECT count(*) FROM share_links WHERE NOT restricted AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at>now())),
                'active_direct_tokens',(SELECT count(*) FROM credentials WHERE ingress='direct' AND revoked_at IS NULL AND expires_at>now()),
                'index_errors',(SELECT count(*) FROM page_text_errors e JOIN page_heads h ON h.page_id=e.page_id AND h.live_no=e.revision_no
                JOIN items i ON i.id=h.page_id WHERE site.index_text AND i.trash_id IS NULL AND e.generation=site.index_generation),
                'index_count',(SELECT count(*) FROM page_text),'index_total',(SELECT count(*) FROM page_heads h JOIN items i ON i.id=h.page_id
                JOIN publications v ON v.page_id=i.id AND v.revision_no=h.live_no JOIN submissions sub ON sub.id=v.submission_id
                WHERE i.trash_id IS NULL AND NOT EXISTS(SELECT FROM withdrawals w WHERE w.package_id=sub.package_id))) FROM site").fetch_one(db).await?)
        }
        _ => Err(Error::missing()),
    }
}
fn stale() -> Error {
    Error::conflict(
        "settings_changed",
        "Settings changed. Reload before saving again.",
    )
}
