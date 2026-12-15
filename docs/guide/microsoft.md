# Sign in with Microsoft and manage group access

If your team uses Microsoft Entra, select **Sign in with Microsoft** at the Pages sign-in screen. Choose your work account and complete any verification your organization requires. When you follow a restricted link, use the account the owner shared it with. On a phone, finish in the same browser tab.

![Pages sign-in screen with Sign in with Microsoft above the local account form.](images/microsoft/sign-in.png)
*Choose Sign in with Microsoft (1) for your work account. The username and password fields are for local Pages accounts.*

## Recover expired access

A Microsoft group can give you permission to sign in, access to a project, or both. For example, you could still see **My pages** while **Night sky** disappears after a group membership expires.

1. Open the **Management menu** in the upper-right corner and select **Account and tokens**. Choose **Sign in with Microsoft again**. If you're signed out, start at the Pages sign-in screen.
2. Complete sign-in. Reopen **Library** and check the project selector. If you lost a group assignment, ask your administrator to verify the assignment and your admission to Pages.
3. If an agent reports `microsoft_sign_in_required`, open the sign-in link yourself or go to your usual Pages address. After sign-in, retry the same operation with the same operation ID. A still-valid app connection or API token can continue. Keep your password and browser session private.

![Mira Chen's Account page showing membership from sign-in, when it expires and a link to sign in again.](images/microsoft/renew.png)
*With Graph off, check when your sign-in groups expire (1). Choose Sign in with Microsoft again (2) to update them.*

If sign-in fails, start a fresh attempt. An unfinished sign-in expires after ten minutes by default. If Microsoft requires a compliant device or additional verification, complete those steps through your organization. A Pages administrator can check whether your account was invited, disabled or admitted through a group.

## Set up group access as an administrator

You need a multi-user installation. Your operator registers the application with Microsoft, sets up HTTPS and installs the certificate, private key and sign-in encryption key. After enabling multiple users, the operator needs to restart every Pages instance with those credentials. If the setup screen still asks for keys, have the operator check each instance before continuing. Keep a working local administrator account available.

These examples use an isolated Pages installation with a signed test identity provider and a local Graph simulator. The IDs and accounts are examples. The local callback address is hidden.

Open **Management menu → Settings → Microsoft Entra**. On a keyboard, use Tab to move between controls and Space to toggle a checkbox.

1. Enable **Microsoft sign-in**.
2. Enter the **Tenant ID**. Check this carefully. The first save with IDs fixes the tenant for the installation.
3. Enter the **Application client ID** from the registration. Check that **Web callback** matches the registered address.
4. To use group IDs from sign-in, leave Microsoft Graph off and set **Membership lifetime**. The default is `8h`. Your operator must enable security group IDs in the ID token.

![Microsoft Entra settings with sign-in enabled and sample tenant, client and eight-hour membership fields numbered.](images/microsoft/sign-in-groups.png)
*With Graph off, the next Microsoft sign-in updates the user's group list. Source shows the currently saved setting.*

**Never expire sign-in groups** can leave access in place indefinitely after removal from a group. Missing or oversized lists grant no Microsoft group access. An invited person can still use direct or local group permissions. Someone admitted only by a group needs current membership to sign in.

## Map a group and test the setup

1. For automatic directory updates, have your operator obtain administrator consent for Graph and turn on **Use Microsoft Graph to refresh accounts and security groups**. Set **Refresh interval** to a value from `5m` to `24h`. The default is `1h`. Skip this step for sign-in groups.
2. For either source, select **Add mapping**. Enter the group's display name and **Group object ID**. Use a security group with visible membership.
3. Keep **Enabled** selected. Select **Allow sign-in** if this group should admit users. Leave **Create accounts on first sign-in for admitting groups** selected to let eligible people join automatically.
4. Select **Test setup** and check the callback, then **Save Microsoft settings**. Wait for **Microsoft settings updated** and check the saved **Source**. Test a real sign-in using a separate browser. With Graph enabled, enter a **Test user object ID** after saving and test again to see how many saved mappings match.

![Microsoft Graph settings showing the hourly refresh interval, group object ID, admission checkboxes and Test setup button.](images/microsoft/graph-groups.png)
*This group can admit people. Its members need a separate project, folder or page role to see shared material.*

To admit a specific person independently, scroll to **Microsoft users**, enter **Display name** and their **User object ID**, then select **Invite user**. This creates a Pages account. Send the Pages address separately. Ask the project owner to [assign a role](teams.md).

![Microsoft users showing the invitation form and Mira Chen's admission through a group, sign-in source and expiry.](images/microsoft/claims-user.png)
*Invite someone with their user object ID (1) and Invite user (2). Mira already joined through a mapped group (3). Her sign-in groups have an expiry (4).*

## Check changes and failures

Under **Microsoft users**, find the person and compare **Admission**, **Source** and **Observed**. For sign-in groups, check **Expires**. For Graph, check **Last checked**, **Next check** and any error code. Select **Refresh now** to queue a check, then reload after it runs. When Microsoft limits requests, wait until the next scheduled attempt.

![Mira Chen's current Graph membership with observation time, next scheduled check and Refresh now button.](images/microsoft/sync.png)
*Choose the right person (1). Compare the last successful observation (2) with the check schedule (3). Refresh now (4) queues a check for this person.*

![Mira Chen marked Needs refresh with the next check time and a directory throttling error.](images/microsoft/failure.png)
*Needs refresh (1) signals a problem. Check when Pages will try again (2). Here directory_throttled (3) means Microsoft asked Pages to wait.*

- **Needs refresh** can mean a check failed. Graph retains the last confirmed membership during an outage, which can delay removals. Disable a user or mapping locally when access must stop immediately.
- **Blocked** means Pages detected a disabled or missing Microsoft account. Verify the account in Entra and let Graph check again. A local disable still applies. Previously revoked sessions and tokens stay revoked.
- Changing mappings or switching sources clears earlier group evidence. Allow Graph to refresh, or have people sign in again when using sign-in groups. Turning off Microsoft sign-in ends Microsoft-backed sessions and revokes their app connections and API tokens.
