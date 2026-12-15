# Project and sharing HTTP reference

The management API uses `/api/v1` and a signed-in browser session. Send the session's `X-CSRF-Token` header on writes and preview requests. Include a fresh UUID `operation_id` in each mutation body and reuse it only to retry that exact request. Omit `operation_id` and `confirmation` when requesting a preview. An agent credential cannot manage access or create links.

A signed `confirmation` is valid for five minutes in the session that requested it. Always show the preview to the person approving the change. If a request returns HTTP 409 with `preview_stale`, obtain a new preview and review it before proceeding.

## Projects and grants

A project owns a tree. Each person has a private **My pages** root. A team project has one named owner and optional members. Both kinds allow explicit folder and page grants in multi-user mode. Administrators can provision projects and groups. Project content and sharing still require the corresponding project authority.

| Endpoint | Request and result |
| --- | --- |
| `GET /principals?q=astro&item_id={id}` | Owners supply one active item or shared `project_id`. Only administrators can omit both for user management. Search 2–200 characters of a display name. Returns up to 12 eligible matches with `id`, `kind` and `display_name`. Local login names are private. Lookup limits across replicas are 30 requests per session per minute and 120 per person per ten minutes. |
| `POST /projects` | Administrator provides `name` and an enabled person's `owner_id`. Returns project ID and versions. |
| `PATCH /projects/{id}` | Team owner supplies `name` and `access_version`. |
| `POST /projects/{id}/transfer-owner-preview` | Current team owner supplies a different enabled person's `owner_id` and the current `access_version`. Returns the intended owner, project versions, counts of content, grants and active links, the former owner's `remaining_role` or null, and `confirmation`. |
| `POST /projects/{id}/transfer-owner` | Send the same two fields plus the reviewed `confirmation` and `operation_id`. Sign-in must be within five minutes for both requests. Existing grants and links remain. The former owner can lose project access. |
| `GET /projects/{id}/members` | Team owner retrieves direct project membership and current `access_version`. |
| `GET /projects/{id}/audit` | Project owner retrieves recent project activity, including membership changes. |
| `GET /items/{id}/grants` | Owner retrieves direct `grants`, read-only `inherited` entries and the project's current `access_version`. Inherited entries identify the source through `via` (owner, project or folder), `source_id` and `source_name`. |
| `PUT /projects/{id}/members` or `PUT /items/{id}/grants` | Owner submits the complete replacement list with its expected access version. Each recipient appears once. An empty list removes the direct grants at this scope. |
| `GET /items/{id}/access` | Inspect your effective role and access sources. The owner can add `user_id` to inspect another person's access. |

For example, grant one person Viewer and one group Manager by sending this body to the folder's grants endpoint.

```json
{
  "operation_id": "26fc25c4-3895-4b51-ac1e-fd3896ca4b71",
  "access_version": 3,
  "grants": [
    {"principal_id": "3dfab545-1ba5-494e-8914-895c5484b9cb", "role": "viewer"},
    {"principal_id": "df15f831-661a-4819-ba34-ec2e9efb96b3", "role": "manager"}
  ]
}
```

Assignable roles in ascending order are `viewer`, `contributor` and `manager`. The strongest active grant wins across the project, folders, the item itself and groups. Folder access flows down the tree. An item-only recipient can browse that subtree from **Shared with me** without seeing private ancestors or siblings. Removing a direct grant leaves any independent rights intact.

The access version applies to the entire project. If another action changed it, a write returns HTTP 409 with `access_conflict`. Read again and check the current audience before submitting a new operation. Send only `principal_id` and `role` for each direct entry. A grant marked `disabled: true` can be kept unchanged or removed. Adding or changing a disabled recipient, duplicating a recipient or assigning an invalid role fails the entire request.

## View-only links

Only the owner may issue, inspect or revoke a page link. Links never confer library, source management or history access. A viewer can inspect any file delivered to their browser. Keep secrets out of published packages.

1. Use `GET /pages/{page_id}/links` to retrieve `access_version` and link metadata, including recipients, revision, expiry and revocation time.
2. Use `POST /pages/{page_id}/link-preview` with the five fields shown below. This example shares a fixed revision with one group and no expiry.
3. Check `title`, `revision`, `restricted`, `recipients`, `person_count` and `expires_at`. Named groups have a current `member_count`. Only site administrators see their eligible `members`. The total counts each person once. An unrestricted audience has no named recipients and anyone with the link can read it.
4. Send the same body plus the returned `confirmation` and a new `operation_id` to `POST /pages/{page_id}/links`. A change to a group's eligible members invalidates the preview even if the count stays the same.
5. Copy the returned `url` immediately. The secret is present only in that first response, in the URL fragment after `/s#`. If it is lost, revoke the link and issue another.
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

Both `snapshot_no` and `expires_at` are required. The interface suggests a fixed revision and a 30-day expiry. Set `snapshot_no` to an available published revision or to null for a live link that automatically follows future publications. Use a future RFC 3339 timestamp for `expires_at` or null to choose no expiry. A restricted link requires multi-user mode and a signed-in current recipient, directly or through an eligible group. Forwarding the address alone grants no additional access.

With public sharing enabled, set `restricted` to `false` and send an empty `recipient_ids` array to let anyone with the link view the page. This works in single-user mode too. Turning public sharing off revokes existing public links permanently. Enabling it again permits new links.

See the [library reference](library.md) for browsing and how moves, project transfers and Trash affect access.
