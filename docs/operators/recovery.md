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

2. Create a new key in a protected directory on the approved runner. Supply the resulting protected file to this operator's command environment only. Give the database administrator the digest and UUID. Keep the key itself out of SQL, logs and command arguments.

   ```sh
   umask 077
   key_file=$(mktemp /run/pages-admin/recovery.XXXXXXXX)
   openssl rand -hex 32 | tr -d '\n' > "$key_file"
   test "$(wc -c < "$key_file")" -eq 64 || exit 1
   chmod 0400 "$key_file"
   sha256sum < "$key_file"
   ```

   Pages hashes the 64 lowercase hexadecimal characters without a trailing newline. Use the first field of the `sha256sum` output as the digest.

3. As `pages_owner`, use an authenticated `psql` session connected to the correct Pages database. These prompts accept a UUID and a digest. This statement enrolls a new operator or **replaces that operator's previous key**. Confirm it returns exactly the intended user.

   ```sql
   \prompt 'Operator user UUID ' operator_id
   \prompt 'SHA-256 digest of the key file ' key_digest
   INSERT INTO pages.recovery_operators(user_id, token_hash, security_version)
   SELECT u.id, decode(:'key_digest','hex'), u.security_version
   FROM pages.users u
   WHERE u.id = :'operator_id'::uuid AND u.administrator
     AND EXISTS (SELECT FROM pages.effective_principals(u.id) WHERE id = u.id)
   ON CONFLICT (user_id) DO UPDATE
      SET token_hash = excluded.token_hash,
          security_version = excluded.security_version,
          disabled_at = NULL
   RETURNING user_id;
   ```

4. Configure `PAGES_RECOVERY_KEY_FILE` for this operator in the protected runner. The command checks the key binding, account security version, administrator status and current admission. A security reset, role change or restored database invalidates an older binding. Enroll a new key after confirming the operator should retain that authority.

Disable a key immediately when its operator leaves or the key may have been exposed. Use the same owner session with the intended `operator_id` variable and remove the old file through the runner's secret management process.

```sql
UPDATE pages.recovery_operators SET disabled_at = clock_timestamp()
WHERE user_id = :'operator_id'::uuid RETURNING user_id;
```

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
