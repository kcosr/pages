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

For a planned departure, have the current owner transfer each shared project while they still have access. For an unexpected disable or confirmed directory block, protect the account immediately. Team members retain their own grants on shared projects. The person's private library is suspended. Keep it private unless there is explicit authority to convert it.

If the person returns before conversion, restore their account and review the suspended personal library before resuming access. Reissue any sharing links deliberately. Once a conversion has completed, the recovered project belongs to its new owner. A returning user gets an empty private library.

## Enroll an independent operator

Ownership recovery needs an administrator who requests the change and a different authorized operator who decides it. The operator must be a current, admitted Pages administrator, distinct from the requester, original owner and proposed recipient. If no independent operator is available, leave the ownership change pending or let it expire.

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

1. Have the requesting administrator sign in again. Within five minutes, open **Settings → Recovery** and identify the affected owner and project. Choose **Request recovery**, select the proposed owner and provide a reason. Personal library conversion also requires a reference to the organization's explicit authorization. Do not paste credentials or protected source documents into either field.
2. Send the returned request UUID to the independent operator using the approved internal workflow. A pending request expires in 24 hours and conveys no content access.
3. As the operator, inspect the request through the protected runner. Compare the immutable identifiers with the departure record and independently verify any conversion authorization. The inspection returns identifiers, reason, expiry and impact counts. Keep the output private.

   ```sh
   pages admin recovery inspect "$request_id"
   ```

4. If approved, run `pages admin recovery apply "$request_id"`. To decline, run `pages admin recovery reject "$request_id"`. Only the operator channel can decide. A repeated terminal decision fails. If a reply is lost, inspect the same UUID before taking further action.
5. Inspect the resulting state and review the audit event. The transaction rechecks the block, current requester authority, recipient, project and account versions and expiry. A stale request is cancelled. An owner who has returned cannot be reassigned through the old request. Obtain a new request only if the change is still justified.

**Shared reassignment** preserves library content, history and other members' grants. It removes the former owner's direct grants and project token bindings. **Personal conversion** preserves content and history, changes the project to a team project, and removes all previous project and item grants and token bindings. Both operations revoke existing sharing links, view tickets and purge confirmations. The approving operator receives no new content rights.
