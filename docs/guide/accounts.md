# Manage your account, agent tokens and site settings

Open the **Management menu** at the top right. In focus mode, choose **Show navigation** first. On a phone, tap the same three-line menu. You can also press Tab to reach a control, Enter to open it and Escape to close a dialog.

![Pages menu showing Account and tokens, Settings and Sign out for Ada.](images/accounts/menu.png)

*1. Account and tokens opens your personal settings. 2. Administrators also see Settings. 3. Sign out ends this browser session.*

## Give an agent permission to submit updates

Suppose an agent needs to read **Through Webb’s eyes**, edit its files and send you a proposal. Give the agent a separate token for this job. Choose a name you will recognize when you need to replace it.

1. Open **Account and tokens** and choose **New token**. Enter a **Token name**, such as **Field guide updates**.
2. Select **Direct** for a client that connects to Pages itself, or **Broker** for a managed connection. Set **Expiry in days** from 1 to 90. If you see **Projects**, choose just the projects this agent needs.
3. Under **Permissions**, select **Browse folders and titles**, **Read published source and history** and **Submit drafts**. With these settings, a person must publish the agent's proposals.
4. Choose **Create token**. If you selected multiple projects, check the scope before confirming.

![Create agent token dialog with the name, route, expiry, permissions and Create token highlighted.](images/accounts/permissions.png)

*Review the name (1), connection and expiry (2), and permissions (3) before creating the token (4).*

**Copy the token before closing this dialog.** Select **Copy**, store the value in your client's private credential store, then select **Done**. If your browser blocks clipboard access, select the text and copy it manually. Keep it out of pages, chat messages and screenshots.

![Token result with its value hidden and the Copy and Done controls marked.](images/accounts/copy.png)

*Copy (1) is available once. After Done (2), the account lists the token without its secret.*

If you lost the value or the request timed out, open **Account and tokens** again. Look for the name and issue time. Revoke any token whose value you missed, then create a replacement.

### When to grant more permissions

- **Create folders** lets the agent organize new pages in locations where you can create folders.
- **Publish immediately when policy permits** lets an agent publish without waiting for review when both your role and the site policy allow it.
- **Publish to shared audiences** also allows eligible immediate updates to shared pages and live links. Check the audience before enabling this permission.
- **Discovery only** is a Broker option for administrators who need to register tool definitions. It grants no access to page content.

Your current permissions still apply. Test the connection by asking the agent to list the allowed project. Then [submit a page](publishing.md) and check **Drafts**. If the agent cannot connect, check its route, expiry, project selection and permissions.

## Replace or revoke a token

For a planned replacement, create a new token and test it with the agent first. If a token was exposed, revoke it immediately. On **Account and tokens**, choose **Revoke** beside the affected name.

1. Select **Security incident** if someone else may have used it. This also blocks publication of pending proposals made with that token. Leave it clear for routine replacement.
2. Choose **Revoke token**. Existing clients using it lose access.

![Revoke dialog with the security incident option and final Revoke token button.](images/accounts/revoke.png)

*Use the incident option (1) for a suspected compromise. Confirm with Revoke token (2).*

Look for **Revoked** and the time beside the old name. If you revoked the wrong token, create a new one and update the client.

![Account screen with New token, the revoked Field guide updates entry and Change password.](images/accounts/account.png)

*New token (1) creates a replacement. The previous record (2) shows its status. Local accounts also have Change password (3).*

## Change your password or sign out

**Changing your password ends all your sessions and revokes your agent tokens.** Save drafts and plan to reconnect affected agents. For a local account, expand **Change password**.

1. Enter your **Current password**.
2. Choose a **New password** of at least 12 characters.
3. Select **Change password**, confirm, then [sign in again](start.md). Create new tokens for agents that still need access.

![Change password form showing both empty password fields and the confirmation button.](images/accounts/password.png)

*Enter the current password (1) and new password (2) before confirming the change (3).*

If you use Microsoft sign-in, manage your password with your organization. If you forget your local password, contact your Pages operator. To leave a shared device, save your work, open the **Management menu** and choose **Sign out** beside your name. Check that the sign-in screen appears. Signing out leaves your agent tokens active.

## Decide which agent submissions need review

Administrators can open **Settings** and choose **Publishing**. Under **Agent publishing**, a checked box requires a person to review and publish that kind of submission.

1. Check **New pages** to hold first publications for review.
2. Check **Updates to existing pages** to hold changes, including restores. Check both boxes to review all agent publications.
3. Read the summary and select **Save publishing policy**. Existing drafts stay in review.

![Agent publishing settings with review required for updates and the Save publishing policy button.](images/accounts/policy.png)

*This setup permits eligible new pages (1) and requires review of updates (2). Save the policy (3) to apply it to future submissions.*

Clearing a box allows immediate publication only when the agent also has the necessary permissions. An agent can still submit a draft deliberately. Check the next submission's receipt to see whether it was published or queued.

## Control access and search across the site

Scroll down to **Site settings**. These choices affect the whole installation.

1. **Allow direct agent connections** lets clients connect directly. Turning it off blocks direct tokens. Verify your Broker connection first.
2. **Allow anyone with the link** lets owners issue public viewing links. Turning it off revokes existing public links. Turning it back on does not restore them.
3. **Index published page text** adds a text option to [library search](search.md). Use **Refresh index progress** to check how many published pages are ready.
4. **Enable Empty Trash** lets owners permanently remove all trashed items from an owned project after signing in again and confirming the selection. Enabling this control alone leaves the contents untouched.
5. Choose **Save site settings**. Review the number of affected tokens or links and confirm any access changes.

![Site settings with direct agents, public links, text indexing, Empty Trash and the save button marked.](images/accounts/site.png)

*Choose the controls (1–4) and save them together (5). The separate publishing policy above has its own save button.*

If prompted, choose **Sign in again**, return to the setting and repeat the action within five minutes. If another administrator changed the settings, reload and check the current choices before saving again.

## Check storage and upload limits

In **Account and tokens** open **Storage and uploads** to see the space used by each project you own. Revisions, private drafts and items in Trash count toward the limit, including unchanged files in each new package. Current upload reservations count separately. Finish an upload or wait for its reservation to expire before retrying.

![Open storage panel with the owner’s project, active reservations and Refresh storage button.](images/accounts/storage.png)

*Open the panel (1), compare reserved bytes and upload slots (2), then select Refresh storage (3) to check again.*

## Check recent activity

Open **Settings** and select **Activity**. Expand a row to see its actor and available details. For example, after revoking the token, look for **revoke token** at the corresponding time. Project details may be hidden if you are not the owner.

![Activity tab with a recent token revocation row and Refresh activity highlighted.](images/accounts/activity.png)

*The Activity tab (1) lists the latest events first. Expand an event (2) or use Refresh activity (3) to check for new events.*
