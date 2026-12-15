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

Protect and remove the intermediate `client.pem` after verifying the conversion. Mount the following files on **every** replica. The secret files must be readable only by the service account, such as mode `0400` on Unix. Set these variables to paths.

| Environment variable | Required file |
| --- | --- |
| `PAGES_MICROSOFT_CERT_FILE` | Public X.509 certificate in DER format, `client.cer` |
| `PAGES_MICROSOFT_KEY_FILE` | Matching unencrypted PKCS#8 RSA private key in DER format, `client.key` |
| `PAGES_MICROSOFT_FLOW_KEY_FILE` | Exactly 32 random bytes, `flow.key` |
| `PAGES_MICROSOFT_PREVIOUS_FLOW_KEY_FILE` | Optional 32-byte decryption key during rotation |

**After enabling multiple users, restart every Pages instance with the Microsoft credentials installed.** Single-user processes skip these files at startup. Confirm each instance reports `configured: true` in the directory settings before enabling Microsoft sign-in. Loading the files requires a restart. Routine changes to group mappings and refresh settings take effect through the administrator interface.

## Register the application

1. In Microsoft Entra, register a single-tenant **Web** application. Use the exact HTTPS management callback, for example `https://pages.example.com/auth/microsoft/callback`. Record the directory tenant ID and application client ID. Restrict assignment to your pilot population.
2. Upload **only** `client.cer` to the registration's certificates. Pages signs [client assertions](https://learn.microsoft.com/en-us/entra/identity-platform/certificate-credentials) with PS256. It uses the [authorization code flow](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow) with S256 PKCE and requests only `openid profile`. It never requests or retains a Microsoft user refresh token. The [Pages OAuth server](oauth.md) issues its own credentials to agents independently.
3. Choose the source of group membership below. Leave unnecessary application permissions ungranted.

### Membership from sign-in

Leave Graph off. To use Microsoft groups, configure the app's ID token to emit security group **object IDs** (`groupMembershipClaims` set to `SecurityGroup`). Missing or [oversized group lists](https://learn.microsoft.com/en-us/entra/identity-platform/id-token-claims-reference) remove Microsoft group access. A malformed group claim also rejects sign-in. Pages never follows links in a token to obtain additional groups.

The default group lifetime is `8h`. Choose a duration from `15m` to `24h`. **Never expire sign-in groups** can let removed members keep access indefinitely. A shorter lifetime clips existing deadlines from their original observation. A longer lifetime applies only to subsequent sign-ins. If a request returns `microsoft_sign_in_required`, have the person sign in again through Pages. The same unexpired agent credential can resume once the required membership is confirmed. Retrying the exact same write uses the original operation ID.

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

## Assign and test access

**Allow sign-in** controls admission. A group mapping alone gives no project role. A local group can include local and Microsoft users. A Microsoft group takes membership from the configured source. Use either kind of group for Viewer or Editor access at a shared project, folder or page, or as a recipient on a restricted link. Only named people can own a project.

- **Viewer** grants library access to the active version. A restricted link grants view access only through that link. A live link follows the active version, including a rollback. A snapshot stays on one previously activated version.
- **Editor** also grants source, history, inactive numbered versions and browser activation rights. Private working drafts stay with their authors. Before granting Editor to a group, check its transitive membership and the page's live links. Activation can change what a wider audience sees.
- **Owner** can manage the whole project. A shared project can have several equal Owners. For continuity, name a second person who can sign in independently of the same admitting group. A personal project has one Owner. See [grant and membership operations](../reference/sharing.md).
- **Agent access** depends on the person's current rights, credential scopes and authorized projects. Granting Editor through a group can make a previously authorized agent eligible to save versions there. Activation requires [additional checks](../reference/sharing.md#agent-activation-policy). Refreshing a Pages OAuth token cannot extend Microsoft group evidence.

Test removal with an invited account and a group-admitted account. A removed group stops contributing to folder browsing, source access, restricted links and agent calls on the next applicable observation or expiry. Other current grants can still authorize the invited person. A person who loses their only admitting group loses admission even if named as an Owner. An Anyone link remains available to anyone with the address.

## Directory HTTP operations

Use a signed-in site administrator session on the management origin. Requests below are relative to `/api/v1/admin/directory`. Send `X-CSRF-Token` for every PUT and POST. Include a fresh UUID `operation_id` in the body of each save, invitation and refresh. Reuse that ID only for an exact retry. The setup test has no operation ID.

| Request | Inputs and result |
| --- | --- |
| `GET` | Read the complete current configuration, version, groups and user observations. `configured` indicates whether this instance loaded credentials. |
| `POST /test` | Send `tenant_id`, `client_id`, `directory_enabled` and optionally a test user's Microsoft `object_id`. The response reports the callback and matched saved groups. |
| `PUT` | Send the current `version`, `tenant_id`, `client_id`, complete `settings`, complete `groups` and `operation_id`. Keep disabled mappings in the list. A successful save returns a summary with the new version. |
| `POST /invite` | Send `display_name`, Microsoft `object_id` and `operation_id`. Returns the local Pages `user_id`. |
| `POST /refresh` | In Graph mode, send the Pages `user_id` and `operation_id`. A successful response confirms that a check is queued. |

Read the directory again with GET after a change to obtain the full updated list. For a queued refresh, compare `last_attempt_at`, `observed_at` and `last_error_code` after the worker runs. If the configuration changed during an edit, reload the current settings and check the changes before submitting a new operation.

## Handle failures and changes

- **Failed or stale directory checks.** Inspect the last successful observation, next attempt and error under **Microsoft users**. Verify consent on access-denied errors. Allow Graph throttling deadlines to elapse. The worker retries transient failures with backoff and discards incomplete batches. **Access can continue on the last confirmed membership throughout an outage.** For immediate removal, disable the user or mapping locally.
- **Disabled or missing account.** A confirmed directory block ends sessions, revokes credentials and suspends the personal project. A later enabled result clears only the directory block. Review any local disable and explicitly **Restore personal project access** as appropriate. Revoked credentials and links stay revoked. Shared projects retain other members’ access. A remaining Owner can remove the departing person. If every Owner is explicitly disabled or directory-blocked, use [independent recovery](recovery.md#when-someone-leaves). Expired claims and missing group membership alone never permit reassignment.
- **Configuration change.** Editing mappings or switching sources discards pending sign-ins and prior Microsoft group evidence. Wait for Graph to check again or have users sign in again. Turning Microsoft off or changing the client revokes Microsoft-backed sessions and agent credentials.
- **Client certificate rotation.** Register the next public certificate first. Use local administration to disable Microsoft sign-in, roll out the matching certificate and private key to all instances, restart, re-enable and verify sign-in before removing the old certificate. Allow for the revocations above. A replica with an unexpected certificate refuses startup while sign-in is enabled. Recover with the registered files.
- **Flow key rotation.** Distribute the new key as the optional decryption key first. Once all replicas accept both keys, promote the new key and move the old key to the optional slot. Retire the old key after every replica has switched and the maximum pending lifetime of 15 minutes has elapsed.

The local signed-provider tests run with `PAGES_TEST_PG_BIN=/path/to/postgresql/bin cargo test --locked --lib microsoft`. They exercise code exchange, token validation, state consumption and Graph changes without tenant credentials. Repeat the pilot checks against your actual registration and Conditional Access policies before rollout.

To exercise the [Microsoft walkthrough](../guide/microsoft.md) in Chromium, build the web app, install the web project's Playwright Chromium and keep service database settings out of the shell. From the repository root, run `PAGES_TEST_PG_BIN=/path/to/postgresql/bin npm --prefix web run guide:capture -- --check microsoft`. The test uses a private PostgreSQL instance and a local signed identity provider. It signs in twice, changes membership sources and verifies that a throttled Graph request leaves the previous observation visible. This check leaves the guide files untouched. Times shown for observations and scheduled checks can change between runs.

## Run the isolated tenant acceptance

The deterministic test above starts ephemeral management and content listeners backed by PostgreSQL. It uses a local signed Microsoft simulator, two synthetic people, a nested group and a restricted link. **A passing simulator test does not establish live tenant acceptance.** Record tenant observations separately.

Use the [interactive tenant check](../../tests/microsoft/tenant.mjs) only on a disposable HTTPS installation and dedicated Microsoft test tenant. It opens visible Chromium windows. Enter credentials and complete Conditional Access in the browser. Leave debugging, tracing and page recording off. Reserve about 30 minutes, including a real 15-minute expiry. A managed browser or device requirement in the test tenant may prevent Chromium sign-in. Resolve that through your identity administrator.

Prepare these fixtures before starting.

1. Turn on **Allow API tokens** in [site settings](oauth.md#optional-personal-api-tokens) on the disposable installation and verify a local recovery administrator. Register the test application. Start in sign-in group mode with lifetime `15m`. Prepare Graph consent for the second half.
2. Put both pilot users in a child security group nested in a parent security group. Use visible groups with no alternate membership path. Assign both users to the application directly if assignment is required. Map **only the parent** in Pages. Enable it, allow sign-in and enable first-login account creation.
3. Pre-invite the first person only. The second must be admitted through the mapped group. Keep other Microsoft accounts out of this installation.
4. As the local recovery administrator, create a disposable **shared project** and activate one harmless page. Check that **Members** shows exactly three entries, the local administrator as its only Owner, the parent group as Viewer and the invited user as a direct Viewer. Leave the page without other grants. Keep these fixtures separate from operational data.
5. Install the web project's locked dependencies and Playwright Chromium. From the repository root, the first command below checks the local dependency without launching a browser or contacting a tenant. Replace every placeholder before explicitly opting in.

```sh
node tests/microsoft/tenant.mjs --check
export PAGES_ENTRA_TEST_ORIGIN=https://pages-pilot.example.com
export PAGES_ENTRA_TEST_TENANT='<tenant UUID>'
export PAGES_ENTRA_TEST_CLIENT='<application client UUID>'
export PAGES_ENTRA_TEST_INVITED='<first Microsoft user object UUID>'
export PAGES_ENTRA_TEST_MAPPED='<second Microsoft user object UUID>'
export PAGES_ENTRA_TEST_PARENT='<parent group object UUID>'
export PAGES_ENTRA_TEST_CHILD='<nested group object UUID>'
export PAGES_ENTRA_TEST_PROJECT='<Pages shared project UUID>'
export PAGES_ENTRA_TEST_PAGE='<Pages active page UUID>'
node tests/microsoft/tenant.mjs --isolated-tenant
```

The runner requires an interactive terminal and confirmation of the isolated tenant ID. It checks the saved tenant, application, mappings and project grants before creating a two-hour restricted link and a one-day, browse-only personal API token in Pages. It reads the Pages session and authorization results. It never administers Entra. Verify the nesting relationship in the portal and perform the requested membership, test-account and connectivity changes **only** on this disposable environment.

Follow the prompts for claims expiry, sign-in renewal, Graph activation, removal and restoration of the nested membership, account disable and reactivation, and a fresh local recovery sign-in during a temporary service-side Microsoft outage. Wait for directory changes to propagate before continuing each step. Leave the administrator browser open for cleanup.

A successful run ends with a PASS line. Save the date, build, checks and outcomes without copying credentials, link URLs, cookies or provider responses. The script attempts to revoke the temporary link and token. On interruption or failure, inspect the page's links and the mapped pilot's **Account and tokens** for **Entra pilot acceptance**, then revoke any leftovers. Restore the test tenant's account and membership, service connectivity, initial membership source and any suspended test library. Discard the pilot installation when finished.
