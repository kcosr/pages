# Connect Pages to Microsoft Entra ID

One Pages installation can use one tenant in the public Microsoft cloud. Existing local accounts and groups keep working. Keep a tested local administrator account available for recovery, including during Microsoft outages.

## Prepare the service

1. [Install PostgreSQL](postgres.md), bootstrap the owner and test local sign-in. Serve the management origin over HTTPS. Keep callback query strings, cookies and authorization headers out of proxy, tracing and application logs.
2. On a single-user installation, enable multiple users with the operator database connection. This is permanent. It leaves existing personal pages private.
3. Allow the service to reach `login.microsoftonline.com` over HTTPS. Graph mode also needs `graph.microsoft.com`. Synchronize replica clocks.

```sh
PAGES_OWNER_DATABASE_URL_FILE=/run/pages-admin/owner-url pages admin enable-multi-user --confirm
```

Use a dedicated RSA client certificate and a separate 32-byte key for encrypting unfinished sign-ins. The following example creates a short-lived test certificate in a **new, private directory**. For production, use your organization's certificate process. Keep private material outside the checkout and database.

```sh
umask 077
mkdir pages-entra && cd pages-entra || exit 1
openssl req -x509 -newkey rsa:3072 -nodes -days 90 \
  -subj '/CN=Pages pilot' -keyout client.pem -outform DER -out client.cer
openssl pkcs8 -topk8 -nocrypt -in client.pem -outform DER -out client.key
openssl rand -out flow.key 32
```

Protect and remove the intermediate `client.pem` after verifying the conversion. Mount the following files on **every** replica. The secret files must be readable only by the service account, such as mode `0400` on Unix. Set these variables to paths and restart the service.

| Environment variable | Required file |
| --- | --- |
| `PAGES_MICROSOFT_CERT_FILE` | Public X.509 certificate in DER format, `client.cer` |
| `PAGES_MICROSOFT_KEY_FILE` | Matching unencrypted PKCS#8 RSA private key in DER format, `client.key` |
| `PAGES_MICROSOFT_FLOW_KEY_FILE` | Exactly 32 random bytes, `flow.key` |
| `PAGES_MICROSOFT_PREVIOUS_FLOW_KEY_FILE` | Optional 32-byte decryption key during rotation |

## Register the application

1. In Microsoft Entra, register a single-tenant **Web** application. Use the exact HTTPS management callback, for example `https://pages.example.com/auth/microsoft/callback`. Record the directory tenant ID and application client ID. Restrict assignment to your pilot population.
2. Upload **only** `client.cer` to the registration's certificates. Pages signs [client assertions](https://learn.microsoft.com/en-us/entra/identity-platform/certificate-credentials) with PS256. It uses the [authorization code flow](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow) with S256 PKCE and requests only `openid profile`. It never requests or retains a delegated refresh token.
3. Choose the source of group membership below. Leave unnecessary application permissions ungranted.

### Membership from sign-in

Leave Graph off. To use Microsoft groups, configure the app's ID token to emit security group **object IDs** (`groupMembershipClaims` set to `SecurityGroup`). Missing or [oversized group lists](https://learn.microsoft.com/en-us/entra/identity-platform/id-token-claims-reference) remove Microsoft group access. A malformed group claim also rejects sign-in. Pages never follows links in a token to obtain additional groups.

The default lifetime is `8h`. Choose a duration from `15m` to `24h`. **Never expire sign-in groups** can let removed members keep access indefinitely. A shorter lifetime clips existing deadlines from their original observation. A longer lifetime applies only to subsequent sign-ins. A still-valid agent token can resume after its owner signs in again. Retrying a write uses the original operation ID.

### Membership from Microsoft Graph

On the same dedicated application, request the **application** permissions `User.Read.All` and `GroupMember.Read.All` and grant tenant administrator consent. Pages uses [client credentials](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-client-creds-grant-flow) for `https://graph.microsoft.com/.default`. The application token stays in process memory. Verify the pilot account returns an explicit `accountEnabled` value before rollout.

Pages checks [the user's account](https://learn.microsoft.com/en-us/graph/api/user-get?view=graph-rest-1.0) and [transitive membership](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0) in batches of up to 20 enabled mappings. Use security groups with visible membership. Graph mode ignores token groups. Initial or unconfirmed accounts require a successful check. The worker checks linked accounts on startup and every `1h` by default, configurable from `5m` to `24h`. Ordinary page, asset and agent requests use PostgreSQL.

## Verify and enable

1. As the local administrator open **Settings → Microsoft Entra**. Turn on **Microsoft sign-in**, enter both IDs and select the source. **The first save with IDs pins this installation to the tenant.** Check the IDs before saving.
2. Select **Test setup** and compare the displayed callback with the registration. This checks discovery and signing keys. In Graph mode it also checks Graph access and the saved group mappings. With a test user object ID it reports the number of matched saved groups. Only an actual browser sign-in verifies the portal redirect and interactive code exchange.
3. Use **Add mapping** for each security group. Choose **Allow sign-in** only for groups that should admit users. Enable **Create accounts on first sign-in for admitting groups** for automatic creation. Save settings, then repeat the setup check for the new mappings. Up to 200 distinct mappings are supported, counting disabled entries. Disable obsolete mappings to retain their history.
4. Alternatively use **Invite user** to preprovision a specific user in this tenant. Verify the user object ID. This creates a Pages account without sending email. In Graph mode the directory supplies the display name and account status. Identities are bound to [tenant and object IDs](https://learn.microsoft.com/en-us/entra/identity-platform/claims-validation). A matching email address never links two accounts.
5. [Grant access](../guide/teams.md) to a project, folder or page. Admitting a person gives them a personal library. Shared content requires independent grants. A group-admitted user must retain an admitting membership. An invited user can retain direct or local access after losing Microsoft group membership.
6. In a separate browser, test an admitted person and a person outside the pilot. Check a real group removal, then restore it and verify a fresh observation. In Graph mode include a nested group and **Refresh now**. For sign-in groups, test expiry and [interactive renewal](../guide/microsoft.md). Finally disable a pilot account and verify that old sessions, agent tokens and personal links stay revoked after reactivation.

Pending sign-ins expire after `10m` by default (`2m` to `15m`). The default cap is 10,000 pending flows (100 to 100,000). Use whole-number durations with one unit. Session, agent credential and membership lifetimes are independent.

## Handle failures and changes

- **Failed or stale directory checks.** Inspect the last successful observation, next attempt and error under **Microsoft users**. Verify consent on access-denied errors. Allow Graph throttling deadlines to elapse. The worker retries transient failures with backoff and discards incomplete batches. **Access can continue on the last confirmed membership throughout an outage.** For immediate removal, disable the user or mapping locally.
- **Disabled or missing account.** A confirmed directory block ends sessions, revokes credentials and suspends the personal project. A later enabled result clears only the directory block. Review any local disable and explicitly **Restore personal project access** as appropriate. Revoked credentials and links stay revoked.
- **Configuration change.** Editing mappings or switching sources discards pending sign-ins and prior Microsoft group evidence. Wait for Graph to check again or have users sign in again. Turning Microsoft off or changing the client revokes Microsoft-backed sessions and agent credentials.
- **Client certificate rotation.** Register the next public certificate first. Use local administration to disable Microsoft sign-in, roll out the matching certificate and private key to all instances, restart, re-enable and verify sign-in before removing the old certificate. Allow for the revocations above. A replica with an unexpected certificate refuses startup while sign-in is enabled. Recover with the registered files.
- **Flow key rotation.** Distribute the new key as the optional decryption key first. Once all replicas accept both keys, promote the new key and move the old key to the optional slot. Retire the old key after every replica has switched and the maximum pending lifetime of 15 minutes has elapsed.

The local signed-provider tests run with `PAGES_TEST_PG_BIN=/path/to/postgresql/bin cargo test --locked --lib microsoft`. They exercise code exchange, token validation, state consumption and Graph changes without tenant credentials. Repeat the pilot checks against your actual registration and Conditional Access policies before rollout.
