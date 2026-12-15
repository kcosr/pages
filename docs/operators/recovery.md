# Recover access and project ownership

Use the [operator database connection](postgres.md#connect-and-verify) for recovery. Keep `PAGES_OWNER_DATABASE_URL_FILE` in a protected operator environment. The service uses separate runtime credentials. Never give a user direct database access to carry out an ownership change.

## Restore a local login

For a lost password in single-user mode, run the following command from the operator environment. Enter and confirm the replacement password at the prompt.

```sh
pages admin reset-owner-password
```

The command resets the sole local administrator, invalidates their sessions and credentials, and preserves their library. It cannot create an account or change the installation mode.

In multi-user mode use the operator command for a current or former local administrator. Replace the sample login with the person's verified local login.

```sh
pages admin reset-admin-password --login ada
```

Both commands support a protected `--password-file` for noninteractive use. Never pass the password itself on the command line. A password reset does not remove an administrative disable. Microsoft users must recover their sign-in through their identity provider.

## When someone leaves

**For a planned departure**, open each shared project and choose **Members**. Any current Owner can assign another enabled person the Owner role and choose **Save access**. Review the current and proposed Owners, your remaining role and the affected content. Choose **Save owner changes** to confirm. Confirm the new Owner can open the project before removing the departing person's role. Owners can remove themselves if an active Owner remains. Groups can be Viewers or Editors. Every change to the Owner set requires a sign-in within five minutes. If access changed during the edit, reload the current membership and check the complete list again.

A [membership change](../reference/sharing.md#change-shared-ownership) preserves item grants, links, versions and activation settings. Check any independent rights through folder grants, group memberships and restricted links. Revoke links deliberately if the audience must change. Anyone links remain usable by whoever has a copy until revoked or expired.

**For an unexpected departure**, disable the account immediately. A confirmed directory block has the same protective effect. The person's sessions and agent credentials are revoked, their personal project is suspended, its sharing links are revoked and its view tickets are removed. Existing shared projects keep their own grants and links. Editors and remaining Owners keep the access they have independently. A disabled author or security-revoked credential can prevent a saved version from being activated. Check the version details before relying on that work.

| Situation | How to proceed |
| --- | --- |
| A shared project has another enabled Owner | Have that Owner update **Members**. No operator decision is available for this project. |
| Every named Owner is disabled or directory-blocked | An administrator can request reassignment. The request identifies the project's recorded custodian. The service checks every Owner again at the operator decision. |
| An Owner lost Microsoft admission through stale claims or a group removal | Check [Microsoft access](entra.md#handle-failures-and-changes) first. Loss of group evidence alone does not qualify the project for recovery. Confirm a departure before explicitly disabling an account. |
| The personal project belongs to a disabled or directory-blocked person | Keep it suspended and private unless there is explicit organizational authority to convert it into a shared project. Personal projects cannot have additional Owners. |

If the person returns before conversion, restore their account and review **Restore personal project access** before resuming access. Existing item grants can then apply again. Reissue sharing links deliberately. After conversion the recovered project stays with its new Owner. A returning user gets an empty private library.

## Enroll an independent operator

Ownership recovery needs an administrator who requests the change and a different authorized operator who decides it. The operator must be a current, admitted Pages administrator, distinct from the requester, every original Owner and the proposed recipient. If no independent operator is available, leave the ownership change pending or let it expire.

A trusted database administrator binds the operator's immutable Pages user ID to a separate recovery key. Protect the owner connection and the key through a managed command runner that authenticates the operator and allows only the intended commands. The database owner can change bindings and read data directly. Keep that database login restricted to the trusted runner and database administrators. A shared shell with unrestricted owner credentials cannot enforce separation of duties.

1. Confirm the operator's identity independently. Retrieve their UUID from the administrator user list or the following owner query. Never select a person solely by display name.

   ```sql
   SELECT u.id, u.local_login, p.display_name
   FROM pages.users u JOIN pages.principals p USING (id)
   WHERE u.administrator AND p.disabled_at IS NULL;
   ```

2. Set `operator_id` to the verified UUID. Create a new key in a protected directory on the approved runner. Keep the key and its digest out of logs, SQL and command arguments. The runner must already have its own protected `PAGES_OWNER_DATABASE_URL_FILE`.

   ```sh
   umask 077
   key_file=$(mktemp /run/pages-admin/recovery.XXXXXXXX) || exit 1
   openssl rand -hex 32 > "$key_file" || exit 1
   chmod 0400 "$key_file" || exit 1
   export PAGES_RECOVERY_KEY_FILE="$key_file"
   pages admin recovery-operator enroll "$operator_id"
   ```

3. Confirm that the result names the correct UUID and says `enrolled`. Store the protected key durably with the runner’s secret manager. Provision it as `PAGES_RECOVERY_KEY_FILE` only for that operator's decision commands. Pages reads 64 lowercase hexadecimal characters with an optional trailing newline and stores only their SHA-256 digest. Enrollment requires a currently admitted administrator and fails if that user or key already has a binding.

4. Use a newly generated key file after a security reset, administrator role change, rotation or restore. Confirm the operator should retain that authority, create and protect a fresh file as above and set `PAGES_RECOVERY_KEY_FILE` to the new path. Run the following command. It replaces an existing binding, including one previously disabled, and invalidates its prior key.

   ```sh
   pages admin recovery-operator replace "$operator_id"
   ```

Disable a binding immediately if the operator leaves or a key might have been exposed. The owner channel can disable a key even if the key file is lost or the operator can no longer sign in.

```sh
pages admin recovery-operator disable "$operator_id"
```

Remove retired key files through the runner’s secret management process. Review `recovery_operator.enrolled`, `recovery_operator.replaced` and `recovery_operator.disabled` in the administrator audit log. Each records the affected user ID and resulting state. Retain the runner's authenticated log to identify which database administrator made the change.

## Request and decide

1. Have the requesting administrator sign in again. Within five minutes, open **Settings → Recovery** and verify the project and all affected Owners. Choose **Request recovery**, select the proposed owner and provide a reason. Personal library conversion also requires a reference to the organization's explicit authorization. Do not paste credentials or protected source documents into either field.
2. Send the returned request UUID to the independent operator using the approved internal workflow. A pending request expires in 24 hours and conveys no content access.
3. As the operator, inspect the request through the protected runner. The inspection returns identifiers, reason, expiry and current impact counts. Compare the full `old_owner_ids` list with the departure record and independently verify any conversion authorization. These IDs remain in the request and audit history after the decision. The `memberships` count includes all direct shared project members, including Owners and groups. Keep the output private.

   ```sh
   pages admin recovery inspect "$request_id"
   ```

4. If approved, run `pages admin recovery apply "$request_id"`. To decline, run `pages admin recovery reject "$request_id"`. Only the operator channel can decide. A repeated terminal decision fails. If a reply is lost, inspect the same UUID before taking further action.
5. Inspect the resulting state and review the audit event. The transaction rechecks all named Owners, current requester authority, recipient, project and account versions and expiry. If any Owner returns before the decision, applying the old request cancels it with `recovery_stale`. Obtain a new request only if the change is still justified.

## Verify the result

Both procedures preserve content, saved versions and activation history. Both revoke existing page links and remove view tickets and outstanding Empty Trash confirmations for the project. The approving operator receives no new content rights.

- **Shared reassignment** makes the recipient the sole Owner. Pages removes all former Owners' project and item grants, project credential bindings, uploads and recent entries. Other people's grants and all existing agent activation rules survive. A returning former Owner may still have access through a group. Check the group's role if that would be inappropriate.
- **Personal conversion** makes the recipient the sole Owner of a new shared project with the existing content. Pages clears all prior project and item grants, project credential bindings, uploads and recent entries. Pages sets the project’s agent activation policy to `human` and every folder and page to `inherit`, including unlisted pages and items in Trash. Only people can activate versions until an Owner explicitly allows agents and the site permits team activation.
- **After either change**, have the new Owner review membership, item grants and inherited activation settings before issuing new links. A project can have more Owners again through **Members**. Inspect the `recovery.applied` event for the incoming Owner and all removed Owners.

For an API-driven recovery, use the administrator's browser session and `GET /api/v1/admin/recoveries`. Review every person in the selected row's `owners` array. Copy `project_id`, `owner_id`, `owner_version`, `access_version` and `tree_version` from that row. The `owner_id` and `owner_version` fields identify one custodian for concurrency checks. The full list determines whose assignments will be removed. POST to the same route with those fields, `new_owner_id`, a fresh `operation_id`, a reason of up to 2,000 characters and `kind` set to `reassign` or `convert`. Include the session's `X-CSRF-Token` header. Only `convert` takes the required `authorization` reference of up to 2,000 characters. The response provides the request `id`, expiry and impact counts for the independent operator.
