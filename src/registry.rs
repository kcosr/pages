//! The browser, direct HTTP and MCP surfaces share these operation names.
use crate::{Actor, Error, Result, contracts};
use serde_json::{Value, json};
use std::sync::LazyLock;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Domain {
    Library,
    Publishing,
    Account,
    Diagnostics,
    OAuth,
    Sharing,
    Recovery,
    Directory,
    View,
    Session,
    Upload,
}
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Access {
    Authenticated,
    Anonymous,
    Session,
    Team,
    Admin,
    TeamAdmin,
    Agent,
}
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    Read,
    Transient,
    Mutation,
    Global,
}
pub struct Operation {
    pub name: &'static str,
    pub method: &'static str,
    pub path: &'static str,
    pub domain: Domain,
    pub access: Access,
    pub mode: Mode,
    pub minimum_role: &'static str,
    pub tool: Option<&'static contracts::Tool>,
}
impl Operation {
    pub fn check(&self, actor: &Actor, input: &Value) -> Result<()> {
        match self.access {
            Access::Agent => {
                let t = self.tool.ok_or_else(Error::internal)?;
                if !t.visible_to(actor) {
                    return Err(Error::forbidden());
                }
                t.validate(input)
            }
            Access::Session => actor.require_session(),
            Access::Team => {
                actor.require_session()?;
                actor.require_multi()
            }
            Access::Admin => actor.require_admin(),
            Access::TeamAdmin => {
                actor.require_admin()?;
                actor.require_multi()
            }
            Access::Authenticated | Access::Anonymous => Ok(()),
        }
    }
    pub fn idempotent(&self) -> bool {
        matches!(self.mode, Mode::Mutation | Mode::Global)
    }
}
macro_rules! registry {
    ($($domain:ident $access:ident $mode:ident $name:ident $method:ident $path:literal $role:literal;)*) => {
        vec![$(Operation{name:stringify!($name),method:stringify!($method),path:$path,domain:Domain::$domain,
            access:Access::$access,mode:Mode::$mode,minimum_role:$role,tool:None}),*]
    }
}

pub fn operations() -> &'static [Operation] {
    static OPS: LazyLock<Vec<Operation>> = LazyLock::new(|| {
        let mut ops = registry! {
            Session Anonymous Read options GET "/auth/options" "public";
            Session Anonymous Transient sign_in POST "/session" "public";
            Session Session Read session GET "/session" "self";
            Session Session Transient sign_out DELETE "/session" "self";
            View Session Transient views POST "/views" "viewer";
            View Anonymous Transient redeem POST "/links/redeem" "link";
            View Anonymous Transient renew POST "/views/renew" "ticket";
            Upload Authenticated Transient upload_bytes PUT "/uploads/{upload_id}/bytes" "contributor";
            Account Session Mutation password POST "/account/password" "self";
            Account Session Read storage_usage GET "/account/usage" "self";
            Account Session Read tokens GET "/account/tokens" "self";
            Account Session Mutation create_token POST "/account/tokens" "self";
            Account Session Mutation revoke_token POST "/account/tokens/{token_id}/revoke" "self";
            OAuth Admin Read oauth_clients GET "/admin/oauth/clients" "administrator";
            OAuth Admin Global register_client POST "/admin/oauth/clients" "administrator";
            OAuth Admin Global set_client PUT "/admin/oauth/clients/{client_id}" "administrator";
            OAuth Session Read connections GET "/account/connections" "self";
            OAuth Session Mutation disconnect POST "/account/connections/{id}/revoke" "self";
            OAuth Session Read consent GET "/oauth/requests/{id}" "self";
            OAuth Session Transient consent_decision POST "/oauth/requests/{id}" "self";
            Account Admin Read settings GET "/admin/settings" "administrator";
            Diagnostics Admin Read diagnostics GET "/admin/diagnostics" "administrator";
            Account Admin Global set_settings PUT "/admin/settings" "administrator";
            Account Admin Read publishing_policy GET "/admin/publishing-policy" "administrator";
            Account Admin Global set_publishing_policy PUT "/admin/publishing-policy" "administrator";
            Account Admin Read audit GET "/admin/audit" "administrator";
            Account Session Read project_audit GET "/projects/{project_id}/audit" "owner";
            Account TeamAdmin Read users GET "/admin/users" "administrator";
            Account TeamAdmin Global create_user POST "/admin/users" "administrator";
            Account TeamAdmin Global update_user PATCH "/admin/users/{id}" "administrator";
            Account TeamAdmin Read groups GET "/admin/groups" "administrator";
            Account TeamAdmin Global create_group POST "/admin/groups" "administrator";
            Account TeamAdmin Global update_group PATCH "/admin/groups/{id}" "administrator";
            Account TeamAdmin Global group_members PUT "/admin/groups/{id}/members" "administrator";
            Directory TeamAdmin Read directory GET "/admin/directory" "administrator";
            Directory TeamAdmin Global set_directory PUT "/admin/directory" "administrator";
            Directory TeamAdmin Global invite POST "/admin/directory/invite" "administrator";
            Directory TeamAdmin Transient directory_test POST "/admin/directory/test" "administrator";
            Directory TeamAdmin Mutation refresh POST "/admin/directory/refresh" "administrator";
            Sharing Team Read principals GET "/principals" "target owner or administrator";
            Sharing TeamAdmin Mutation create_project POST "/projects" "administrator";
            Sharing Team Mutation rename_project PATCH "/projects/{project_id}" "owner";
            Sharing Team Read transfer_preview POST "/projects/{project_id}/transfer-owner-preview" "owner";
            Sharing Team Mutation transfer_owner POST "/projects/{project_id}/transfer-owner" "owner";
            Sharing Team Read members GET "/projects/{project_id}/members" "owner";
            Sharing Team Mutation set_members PUT "/projects/{project_id}/members" "owner";
            Sharing Team Read grants GET "/items/{item_id}/grants" "owner";
            Sharing Team Mutation set_grants PUT "/items/{item_id}/grants" "owner";
            Sharing Session Read links GET "/pages/{page_id}/links" "owner";
            Sharing Session Read link_preview POST "/pages/{page_id}/link-preview" "owner";
            Sharing Session Mutation create_link POST "/pages/{page_id}/links" "owner";
            Sharing Session Mutation revoke_link POST "/links/{link_id}/revoke" "owner";
            Recovery TeamAdmin Read recoveries GET "/admin/recoveries" "administrator";
            Recovery TeamAdmin Global request_recovery POST "/admin/recoveries" "administrator";
            Library Session Read item_access GET "/items/{item_id}/access" "viewer";
            Library Session Read recent GET "/recent" "viewer";
            Library Session Read trash_list GET "/trash" "owner";
            Library Session Mutation rename_item PATCH "/items/{item_id}" "manager";
            Library Session Read move_preview POST "/items/{item_id}/move-preview" "manager";
            Library Session Mutation move POST "/items/{item_id}/move" "manager";
            Library Session Read trash_preview POST "/items/{item_id}/trash-preview" "owner";
            Library Session Mutation trash POST "/items/{item_id}/trash" "owner";
            Library Session Read restore_preview POST "/trash/{batch_id}/restore-preview" "owner";
            Library Session Mutation restore_trash POST "/trash/{batch_id}/restore" "owner";
            Library Session Transient empty_preview POST "/trash/empty-preview" "owner";
            Library Session Mutation empty_trash POST "/trash/empty" "owner";
            Publishing Session Read drafts GET "/drafts" "contributor";
            Publishing Session Read review GET "/submissions/{submission_id}/review" "contributor";
            Publishing Session Read submission_files GET "/submissions/{submission_id}/files" "contributor";
            Publishing Session Mutation publish POST "/submissions/{submission_id}/publish" "manager";
            Publishing Session Mutation reject POST "/submissions/{submission_id}/reject" "manager";
            Publishing Session Read withdraw_preview POST "/pages/{page_id}/revisions/{revision}/withdraw-preview" "owner";
            Publishing Session Mutation withdraw POST "/pages/{page_id}/revisions/{revision}/withdraw" "owner";
            Publishing Session Mutation editor_save POST "/editor/drafts" "contributor";
            Publishing Session Read editor_get GET "/editor/drafts/{submission_id}" "author";
            Publishing Session Read editor_files GET "/editor/drafts/{submission_id}/files" "author";
            Publishing Session Mutation editor_discard POST "/editor/drafts/{submission_id}/discard" "author";
            Publishing Session Mutation editor_submit POST "/editor/drafts/{submission_id}/submit" "author";
        };
        for t in contracts::tools() {
            ops.push(Operation {
                name: t.name,
                method: t.method,
                path: t.path,
                domain: match t.name {
                    "list_items" | "list_projects" | "get_page" | "search_pages"
                    | "create_folder" => Domain::Library,
                    _ => Domain::Publishing,
                },
                access: Access::Agent,
                mode: match t.idempotency {
                    "read" => Mode::Read,
                    "operation_id" => Mode::Mutation,
                    _ => Mode::Transient,
                },
                minimum_role: t.minimum_role,
                tool: Some(t),
            })
        }
        ops
    });
    &OPS
}
pub fn lookup(op: &str) -> Result<&'static Operation> {
    operations()
        .iter()
        .find(|o| o.name == op)
        .ok_or_else(Error::missing)
}
pub fn describe() -> Value {
    let rows:Vec<_>=operations().iter().map(|o|json!({"name":o.name,"method":o.method,"path":o.path,
        "minimum_role":o.minimum_role,"access":format!("{:?}",o.access),"mode":format!("{:?}",o.mode),
        "credentials":match o.access{
            Access::Anonymous=>vec!["anonymous","session"],
            Access::Agent|Access::Authenticated=>vec!["session","agent","oauth"],
            _=>vec!["session"]
        },
        "tool":o.tool.map(|t|t.name),"scope":o.tool.map(|t|t.scope)})).collect();
    Value::Array(rows)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decisions_and_access_changes_are_never_tools() {
        let mut methods = std::collections::HashSet::new();
        let mut names = std::collections::HashSet::new();
        for o in operations() {
            assert!(methods.insert((o.method, o.path)));
            assert!(names.insert(o.name));
            assert_eq!(o.tool.is_some(), o.access == Access::Agent);
        }
        for name in [
            "publish",
            "reject",
            "editor_save",
            "set_members",
            "set_grants",
            "create_link",
            "withdraw",
            "set_settings",
            "update_user",
            "empty_trash",
            "update_group",
            "request_recovery",
        ] {
            let o = lookup(name).unwrap();
            assert!(o.tool.is_none() && o.idempotent() && o.access != Access::Anonymous);
        }
    }
}
