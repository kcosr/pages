# Project and sharing HTTP reference

The management API uses `/api/v1` and a signed-in browser session. Send the session's `X-CSRF-Token` header on writes. Include a fresh UUID `operation_id` in each mutation body and reuse it only to retry that exact request. An agent credential cannot manage access or create links.

## Projects and grants

A project owns a tree. Each person has a private **My pages** root. A team project has one named owner and optional members. Both kinds allow explicit folder and page grants in multi-user mode. Administrators can provision projects and groups. Project content and sharing still require the corresponding project authority.

| Endpoint | Request and result |
| --- | --- |
| `GET /principals?q=astro` | Up to 50 enabled matching people and groups with `id`, `kind` and `display_name`. Refine the query when needed. |
| `POST /projects` | Administrator provides `name` and an enabled person's `owner_id`. Returns project ID and versions. |
| `PATCH /projects/{id}` | Team owner supplies `name` and `access_version`. |
| `POST /projects/{id}/transfer-owner` | Current team owner supplies a different enabled person's `owner_id` and `access_version`. Independent grants remain. The former owner can lose access. |
| `GET /projects/{id}/members` | Team owner retrieves direct project membership and current `access_version`. |
| `GET /items/{id}/grants` | Owner retrieves direct grants on a live folder or published page and the project's current `access_version`. |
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

The access version applies to the entire project. If another action changed it, a write returns HTTP 409 with `access_conflict`. Read again and check the current audience before submitting a new operation. Passing a disabled or unavailable recipient, a duplicate or an unassignable role fails the request before any grant is replaced.

## View-only links

Only the owner may issue, inspect or revoke a page link. Links never confer library, source management or history access. A viewer can inspect any file delivered to their browser. Keep secrets out of published packages.

1. Use `GET /pages/{page_id}/links` to retrieve `access_version` and link metadata, including recipients, revision, expiry and revocation time.
2. Use `POST /pages/{page_id}/links` with the chosen audience and revision. This example shares one published revision with one named recipient.
3. Copy the returned `url` immediately. The secret is present only in that first response, in the URL fragment after `/s#`. If it is lost, revoke the link and issue another.
4. Use `POST /links/{link_id}/revoke` with `operation_id` and a current `access_version` to stop future opens and invalidate tickets. Previously downloaded copies can remain.

```json
{
  "operation_id": "a452e58a-f9bb-43e4-a7a5-9d36ccd728ac",
  "access_version": 4,
  "restricted": true,
  "recipient_ids": ["df15f831-661a-4819-ba34-ec2e9efb96b3"],
  "snapshot_no": 3,
  "expires_at": null
}
```

Use `snapshot_no: null` for a live link following future publications. A snapshot must identify an available published revision. Optional expiry uses a future RFC 3339 timestamp. A restricted link requires multi-user mode and a signed-in current recipient, directly or through an eligible group. Forwarding the address alone grants no additional access.

With public sharing enabled, set `restricted` to `false` and send an empty `recipient_ids` array to let anyone with the link view the page. This works in single-user mode too. Turning public sharing off revokes existing public links permanently. Enabling it again permits new links.

See the [library reference](library.md) for browsing and how moves, project transfers and Trash affect access.
