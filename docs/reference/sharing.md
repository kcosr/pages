# Project and sharing HTTP reference

All routes below use `/api/v1` on the management origin and a signed-in browser session. Send the session's `X-CSRF-Token` on writes and preview requests. Include a fresh UUID `operation_id` in each mutation body and reuse it only to retry that exact request. Omit `operation_id` and `confirmation` when requesting a preview. An agent credential cannot manage access, set policy or create links.

## Projects and grants

Each person owns one private **My pages** project. A shared project has one or more named Owners with equal authority. In multi-user mode an Owner can share individual folders and pages in either kind of project. Site administrators can provision projects and groups. They need independent permission to see or manage project content.

| Role | What it allows |
| --- | --- |
| `viewer` | Browse authorized folders and open the active version. |
| `editor` | Viewer access, plus creating pages and folders, reading available source and version history, saving versions, activating or reactivating versions and organizing within [move limits](library.md#organize). |
| `owner` | Editor access, plus project membership, grants, links, activation policy, withdrawal, Trash, recovery and changes to the audience. Only named people can own a project. |

The strongest active role wins across project membership, direct grants, groups and ancestor folders. A weaker direct grant cannot limit an inherited role. A folder grant flows to its descendants. A recipient with only an item grant can open it through **Shared with me** without seeing private ancestor names or siblings. Removing a role leaves any other independent rights intact.

**Editor access includes inactive numbered versions and their files.** A private working draft remains visible only to its author with continuing edit rights. An author or Owner can discard a numbered version before its first activation. A link recipient has no library role by virtue of that link.

| Endpoint | Request and result |
| --- | --- |
| `GET /principals?q=astro&item_id={id}` | Owners supply one listed `item_id` or shared `project_id`. Only administrators can omit both, for example to select a first Owner. Search 2–200 characters of a display name. Returns up to 12 eligible matches with `id`, `kind` and `display_name`. Local login names are private. Limits across replicas are 30 requests per session per minute and 120 per person per ten minutes. |
| `POST /projects` | An administrator supplies `name` and an enabled person's `owner_id`. Returns the shared project ID and versions. |
| `PATCH /projects/{id}` | A shared project Owner supplies `name` and `access_version`. |
| `GET /projects/{id}/members` | A shared project Owner gets all direct `grants`, including **every Owner**, and the current `access_version`. Use this list to edit membership. The project's `owner_id` identifies one custodian and gives that person no extra privileges. |
| `GET /projects/{id}/audit` | Any current Owner gets recent project activity, including changes to membership, policy, grants, groups and links. |
| `GET /items/{id}/grants` | An Owner gets direct `grants`, read-only `inherited` entries and the project's current `access_version`. Inherited entries identify the source through `via` (owner, project or folder), `source_id` and `source_name`. |
| `POST /projects/{id}/members-preview` | Preview a change to the Owner list. Send `access_version` and the entire proposed `grants` list. Returns the impact and a signed `confirmation`. |
| `PUT /projects/{id}/members` | Send the complete replacement membership, including Owners. Include the preview's `confirmation` for any change to the Owner list. People can have any role. Groups can be Viewers or Editors. |
| `PUT /items/{id}/grants` | Replace the direct assignments on this listed page or folder. People and groups can be Viewers or Editors. An empty list removes all direct grants at this scope. |
| `GET /items/{id}/access` | Inspect your effective role and its sources. An Owner can add `user_id` to inspect another person's access. |

## Change shared ownership

Read the current membership. Keep each desired recipient once and send only `principal_id` and `role` per direct entry. Anyone omitted loses their direct project role. For changes limited to Viewers and Editors, send `PUT /projects/{id}/members` directly with `access_version`, `grants` and `operation_id`. Omit `confirmation` in this case.

For any promotion, addition, demotion or removal of an Owner, first send `POST /projects/{id}/members-preview`. This example keeps the first Owner, adds a second person as an Owner and assigns Editor to a group.

```json
{
  "access_version": 3,
  "grants": [
    {"principal_id": "3dfab545-1ba5-494e-8914-895c5484b9cb", "role": "owner"},
    {"principal_id": "437f9166-de86-4ee8-a7dd-4e9f993e79a2", "role": "owner"},
    {"principal_id": "df15f831-661a-4819-ba34-ec2e9efb96b3", "role": "editor"}
  ]
}
```

Check the following fields before saving.

- `owners_before` and `owners_after` show every affected or retained Owner with `id`, `display_name` and `disabled`. Check IDs when names match.
- `remaining_role` gives your resulting project role including group memberships. You can remove or demote yourself. A null role means you lose project-wide access. Separate item grants and links can still apply.
- `project_members` counts all proposed direct entries, including groups and Owners. `pages` and `folders` include Trash and exclude private working copies without a numbered version. `item_grants` and `active_links` count existing item assignments and unexpired, unrevoked links.

To accept, add the returned `confirmation` and a fresh `operation_id` to the same body and send `PUT /projects/{id}/members`. Keep the grant order unchanged. The server checks the full list, the current impact, the project versions and the signing session. A missing, expired or mismatched confirmation returns HTTP 409 `preview_stale`. Review a new preview before retrying. A preview without any Owner changes returns HTTP 400 `invalid_request`.

The confirmation expires after five minutes. Both preview and save require sign-in within five minutes. A stale session gets HTTP 403 `reauthenticate`. Removing the last active Owner returns HTTP 409 `last_active_owner`. A grant marked `disabled: true` can be retained unchanged or removed. Duplicates, invalid roles and new or changed assignments to disabled recipients fail the whole write.

All changes share the project's `access_version`. On HTTP 409 `access_conflict`, read the list again, reconcile the changes and submit a new operation. After giving up ownership, the caller receives the updated version with empty `grants` and `inherited` arrays. Their remaining access depends on the resulting roles. Membership edits preserve existing item grants, links and versions. If all Owners have been disabled or directory-blocked, use [operator recovery](../operators/recovery.md#when-someone-leaves).

## Agent activation policy

The membership and item grant responses flag the effective policy with `agent_activation_allowed`. The Share dialog warns when an authorized agent can change what readers see. The link preview binds this flag to confirmation for live links. Snapshot links always return false for this field.

An Editor or Owner can activate an available version in a browser. Agent credentials have narrower rights. Saving a version alone leaves the active version unchanged. An agent can activate only a version saved by that same credential, before its first activation and while the page's activation counter still matches its base. The person needs current edit rights, the credential needs the project and both `submit` and `activate`, and the effective policy must be `allow`. See [agent operations](agents.md).

| GET or PUT endpoint | Request and result |
| --- | --- |
| `/admin/activation-policy` | An administrator reads or updates `policy_version` and `allow_team_activation`. The default `false` blocks agent activation throughout shared projects. Personal projects are independent of this setting. |
| `/projects/{id}/activation-policy` | An Owner reads or updates `policy` and `access_version`. Choose `human` (default) or `allow`. |
| `/items/{id}/activation-policy` | An Owner reads or updates `policy` and `access_version`. Choose `inherit` (default), `human` or `allow`. Available for folders, listed pages and new pages with a saved version. |

PUT requires a fresh sign-in within five minutes and `operation_id`. Responses for a project or item include the stored `policy`, nearest explicit `source`, resulting `effective` policy, `team_blocked`, `project_id`, nullable `item_id` and current `access_version`. A page override takes precedence over its folders and project. The site setting can still block agents on shared projects. Enabling that setting makes existing `allow` rules effective, so check them before enabling it. These rules also apply when a personal project has live links or item grants. [Converting a personal library](../operators/recovery.md#verify-the-result) to a shared project resets the project to `human` and all its items to `inherit`. Reassigning an existing shared project preserves its activation rules.

## View-only links

Any Owner can issue, inspect or revoke a link for a page that has been active. Links confer no library, source management or history access. A viewer can inspect files delivered to their browser. Keep secrets out of page packages.

1. Use `GET /pages/{page_id}/links` to retrieve `access_version` and link metadata, including recipients, snapshot version, expiry and revocation time.
2. Use `POST /pages/{page_id}/link-preview` with the five fields shown below. This example shares version 3 with one group and no expiry.
3. Check `title`, `version_no`, `restricted`, `recipients`, `person_count` and `expires_at`. Named groups have a current `member_count`. Only site administrators see their eligible `members`. The total counts each person once.
4. Send the same body plus the returned `confirmation` and a fresh `operation_id` to `POST /pages/{page_id}/links`. The confirmation lasts five minutes in that session. A change to a group's eligible membership invalidates the preview even if the count stays the same. On HTTP 409 `preview_stale`, obtain and check a new preview.
5. Copy the returned `url` immediately. The secret appears only in that first response, in the fragment after `/s#`. If lost, revoke the link and issue another.
6. Use `POST /links/{link_id}/revoke` with `operation_id` and a current `access_version` to stop future opens and invalidate tickets. Previously downloaded copies can remain.

```json
{
  "access_version": 4,
  "restricted": true,
  "recipient_ids": ["df15f831-661a-4819-ba34-ec2e9efb96b3"],
  "snapshot_no": 3,
  "expires_at": null
}
```

Both `snapshot_no` and `expires_at` are required. The interface suggests a fixed version and a 30-day expiry. Set `expires_at` to a future RFC 3339 timestamp or null for no expiry. The preview shows the stored expiry in UTC, truncating any fractional digits beyond microseconds.

- **Snapshot** uses the version number of an Active or Previously active version. Inactive, discarded and withdrawn versions are unavailable. The link stays fixed through future activations.
- **Live** uses `snapshot_no: null`. Each new open follows the active version, including a return to an older version. An open tab keeps its original package. If renewal reports `active_version_changed`, reload to see the new version.
- **Restricted** requires multi-user mode, named recipients and a signed-in person who currently qualifies directly or through an eligible group. A forwarded link alone gives no access. Group changes can add or remove readers.
- **Anyone** requires public sharing enabled, `restricted: false` and an empty `recipient_ids` array. Anyone with the link can read it, including in single-user mode. Turning public sharing off revokes existing public links permanently.

Withdrawal blocks every version using the affected package on that page. Pages revokes snapshots of those versions and live links when the affected package is active. Activating a clean version does not revive revoked links. See the [library reference](library.md#organize) for moves, cross-project transfers and Trash.
