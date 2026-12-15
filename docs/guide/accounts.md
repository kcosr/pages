# Manage your account, API tokens and site settings

Open the **Management menu** at the top right. In focus mode, choose **Show navigation** first. On a phone, tap the same three-line menu. You can also press Tab to reach a control, Enter to open it and Escape to close a dialog.

![Pages menu showing Account and tokens, Settings and Sign out for Ada.](images/accounts/menu.png)

*1. Account and tokens opens your personal settings. 2. Administrators also see Settings. 3. Sign out ends this browser session.*

## Create a manual API token

If your client supports [signing in with Pages](oauth.md), connect it in your browser. Use a manual token for a tool that requires one, such as a script that calls the HTTP API.

**API tokens are off by default.** An administrator can [allow API tokens in Site settings](accounts.md#control-access-and-search-across-the-site). When they are off you can still inspect and revoke existing tokens.

Suppose an agent needs to read **Through Webb’s eyes**, edit its files and save a new version. Give the agent a separate token for this job. Choose a name you will recognize when you need to replace it.

1. Open **Account and tokens** and find **API tokens**. Choose **New token**. Enter a **Token name**, such as **Field guide updates**.
2. Set **Expiry in days** from 1 to 90. If you see **Projects**, choose just the projects this agent needs.
3. Under **Permissions**, select **Browse folders and titles**, **Read source and version history** and **Save versions**. This token can save versions for an editor to inspect and activate.
4. Choose **Create token**. If you selected multiple projects, check the scope before confirming.

![Create API token dialog with the name, expiry, permissions and Create token highlighted.](images/accounts/permissions.png)

*Review the name (1), expiry (2), and permissions (3) before creating the token (4).*

**Copy the token before closing this dialog.** Select **Copy**, store the value in your client's private credential store, then select **Done**. If your browser blocks clipboard access, select the text and copy it manually. Keep it out of pages, chat messages and screenshots.

![Token result with its value hidden and the Copy and Done controls marked.](images/accounts/copy.png)

*Copy (1) is available once. After Done (2), the account lists the token without its secret.*

If you lost the value or the request timed out, open **Account and tokens** again. Look for the name and issue time. Revoke any token whose value you missed, then create a replacement.

### When to grant more permissions

- **Create folders** lets the agent organize new pages in locations where you can create folders.
- **Activate own versions** lets an agent make a separate request to activate a new version it saved using this credential. It also needs **Save versions**, Editor access or higher and an [activation policy](accounts.md#choose-where-an-agent-can-activate) that allows it.

Your current permissions still apply. Test the connection by asking the agent to list the allowed project. Then [save a version](publishing.md) and check **Drafts**. If the agent cannot connect, check the site setting, expiry, project selection and permissions.

## Replace or revoke a token

If a token was exposed, revoke it immediately. For a planned replacement, create the new token, update the client’s credential store and try listing the project from that client. Check **Last used** on the replacement token before retiring the previous one.

When the field guide is complete, choose **Revoke** beside **Field guide updates**.

1. Select **Security incident** if someone else may have used it. This also blocks the first activation of any version saved with that token. Check [version history](versions.md) for anything already active that needs withdrawal. Leave it clear for routine replacement.
2. Choose **Revoke token**. Existing clients using it lose access.

![Revoke dialog with the security incident option and final Revoke token button.](images/accounts/revoke.png)

*Use the incident option (1) for a suspected compromise. Confirm with Revoke token (2).*

Look for **Revoked** and the time beside the old name. If you revoked the wrong token, create a new one and update the client.

![Account screen with New token, the revoked Field guide updates entry and Change password.](images/accounts/account.png)

*New token (1) creates a replacement. The previous record (2) shows its status. Local accounts also have Change password (3).*

## Change your password or sign out

**Changing your password ends all your sessions and revokes your API tokens and app connections.** Save drafts and plan to reconnect affected agents. For a local account, expand **Change password**.

1. Enter your **Current password**.
2. Choose a **New password** of at least 12 characters.
3. Select **Change password**, confirm, then [sign in again](start.md). Reconnect any apps you still use and replace required API tokens.

![Change password form showing both empty password fields and the confirmation button.](images/accounts/password.png)

*Enter the current password (1) and new password (2) before confirming the change (3).*

If you use Microsoft sign-in, manage your password with your organization. If you forget your local password, contact your Pages operator. To leave a shared device, save your work, open the **Management menu** and choose **Sign out** beside your name. Check that the sign-in screen appears. Signing out leaves app connections and API tokens active. [Disconnect an app](oauth.md#disconnect-an-app) or revoke a token separately.

## Choose where an agent can activate

The default is **People only**. With this setting you can let agents save versions and keep the final decision in Pages. Changing the policy leaves the current page and existing versions untouched.

1. Open **My pages** at the top level and choose **Agent activation**. For a shared project, open its root as an Owner. If prompted, sign in again and repeat the change within five minutes.
2. To let a suitably authorized agent activate a version it saved, select **People and authorized agents** and choose **Save policy**. This applies wherever folders and pages inherit the project policy.

![My pages activation policy dialog with the agent option selected and Save policy marked.](images/accounts/policy.png)

*Choose who may activate (1), then save the project policy (2). A credential still needs its own activation permission.*

To keep one page under human control, open it and choose **Page actions → Agent activation**. Choose **People only** and **Save policy**. For a whole folder use **Folder actions → Agent activation**. The nearest explicit choice wins. Select **Inherit from parent** to remove an exception. Check the current policy again after moving a page.

![A page’s policy dialog with People only selected while its parent allows agent activation.](images/accounts/override.png)

*Override an inherited choice (1) and save the exception (2). Reopen the dialog to check the result.*

In a shared project a [site setting](teams.md#allow-agent-activation-in-shared-projects) can block agents across the project. It leaves personal libraries under their own owners’ control.

## Control access and search across the site

Administrators can open **Management menu → Settings → Site settings**. These choices affect the whole installation.

1. **Allow API tokens** lets people create and use manual tokens. Turning this off pauses existing tokens. If you enable it again, unexpired, unrevoked tokens work again. OAuth connections are independent.
2. **Allow anyone with the link** lets owners issue public viewing links. Turning it off revokes existing public links. Turning it back on does not restore them.
3. **Index active page text** adds a text option to [library search](search.md). Use **Refresh index progress** to check how many active pages are ready.
4. **Enable Empty Trash** lets owners permanently remove all trashed items from an owned project after signing in again and confirming the selection. Enabling this control alone leaves the contents untouched.
5. Choose **Save site settings**. Review the number of affected tokens or links and confirm any access changes.

![Site settings with API tokens, public links, text indexing, Empty Trash and the save button marked.](images/accounts/site.png)

*Choose the controls (1–4) and save them together (5).*

If prompted, choose **Sign in again**, return to the setting and repeat the action within five minutes. If another administrator changed the settings, reload and check the current choices before saving again.

## Check storage and upload limits

In **Account and tokens** open **Storage and uploads** to see the space used by each project you own. Versions, private drafts and items in Trash count toward the limit, including unchanged files in each new package. Current upload reservations count separately. Finish an upload or wait for its reservation to expire before retrying.

![Open storage panel with the owner’s project, active reservations and Refresh storage button.](images/accounts/storage.png)

*Open the panel (1), compare reserved bytes and upload slots (2), then select Refresh storage (3) to check again.*

## Check recent activity

Open **Settings** and select **Activity**. Expand a row to see its actor and available details. For example, after revoking the token, look for **revoke token** at the corresponding time. Project details may be hidden if you are not the owner.

![Activity tab with a recent token revocation row and Refresh activity highlighted.](images/accounts/activity.png)

*The Activity tab (1) lists the latest events first. Expand an event (2) or use Refresh activity (3) to check for new events.*

## Check the running service

As an administrator, open **Settings → Diagnostics**. Compare the version and SHA-256 fingerprint with the build report from your operator. Verify **PostgreSQL** shows **Ready** and the installed and required migration numbers match. Choose **Refresh diagnostics** after a change.

![Service diagnostics with the executable fingerprint, database status and refresh control.](images/accounts/diagnostics.png)

*Compare the executable fingerprint (1), check the dependencies (2) and refresh the report (3).*

Each report describes the instance that answered this request. In a team installation the report also shows the Microsoft sign-in mode and any Graph refresh failures. For an error, check **Microsoft Entra** in Settings or contact the operator. If the database is offline, the signed-in report may be unavailable. Ask the operator to check readiness on the private health listener.
