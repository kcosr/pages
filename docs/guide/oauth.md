# Connect an app with OAuth

Sign in to Pages in your browser, check what the app wants to do and choose the projects it can use. The app receives its own access. Keep your password and browser session private. You can disconnect an app at any time.

## Sign in from the command line

Pages CLI is already registered. Replace the example address with the one where you sign in to Pages.

```sh
export PAGES_URL=https://pages.example.org
pages login
```

Leave the command running and finish within five minutes. If your browser does not open, follow the printed address on the same computer. Use `pages login --no-browser` to open it yourself. Sign in if prompted, then [review the request](oauth.md#review-the-request). When the browser says you can close the tab, return to your terminal and check that sign-in succeeded.

The default permissions are **Browse folders and titles** and **Save versions**. Check that the project appears before sending your file.

```sh
pages projects
pages create-page ./observations.html --name "Observation log" --json
```

The receipt should say `saved`. Open the `version_url` to check the files and choose whether to [activate the version](versions.md). See [creating pages from a folder](publishing.md) for optional agent activation and receipt recovery.

When you finish using this account on the computer, sign out of the CLI. The versions you saved stay available to editors.

```sh
pages logout
```

An explicit API token takes precedence over a saved login. Before signing in or out, clear `PAGES_TOKEN_FILE` and `PAGES_TOKEN` and remove any `token_file` entry from the profile you are using.

## Connect an MCP client

1. In your client, enter your Pages address followed by `/mcp`, for example `https://pages.example.org/mcp`. Choose Streamable HTTP and OAuth.
2. Use the **Client ID** supplied by your Pages administrator. If the app needs to be registered, give the administrator its callback address and required permissions. See [register an app](oauth.md#register-an-app).
3. Start the connection in your app. Finish in the browser tab it opens. For this example, **Observation assistant** asks to browse folders and save versions.

## Review the request

1. Check your Pages address, signed-in account, app name and callback address. Check the requested resource. The CLI uses `/api/v1` and an MCP client uses `/mcp`.
2. Read **Permissions**. If you did not start this request or the app asks for more access than it needs, choose **Deny access**. To grant fewer permissions, start again from the app with a narrower request.
3. Under **Projects**, select only the projects this app needs. Check **My pages** if the agent will work in your personal library. An app can only act within your own access and the applicable [activation policy](accounts.md#choose-where-an-agent-can-activate).
4. Choose **Allow access** to return to the app. The app can keep access for up to 30 days. On a phone, finish in the same browser. With a keyboard, press Tab to move between controls and Space to toggle a project.

![Consent for Observation assistant showing requested permissions, selected projects and Allow access.](images/oauth/consent.png)

*Read the permissions (1), check the selected projects (2) and allow access (3) only if you recognize the request.*

Ask the app to list your projects and save a new version in **Field guides**. In Pages, open **Drafts** or follow the version link in the receipt.

![Inactive version of Observation log with the app and audience highlighted.](images/oauth/version.png)

*Inactive (1) means readers cannot see these changes yet. Check the author and app (2) and who will see the page after activation (3).*

## Disconnect an app

Open the **Management menu → Account and tokens**. In **Connected apps**, check the app name, projects, permissions and expiry. Select **Disconnect** beside the connection you want to end.

![Connected apps listing for Observation assistant with its project access and Disconnect button.](images/oauth/connection.png)

*Match the app and projects (1) before selecting Disconnect (2).*

Confirm with **Disconnect app**. Requests through this connection stop working. **Disconnect also blocks the first activation of versions saved through this connection.** Check versions already active and [withdraw sensitive files](versions.md#stop-access-to-a-sensitive-package) if needed. To change projects or permissions, start a new connection and review the next request. Signing out of your browser alone leaves app connections active.

![Confirmation to disconnect Observation assistant from the signed-in account.](images/oauth/disconnect.png)

*Choose Disconnect app (1) to end this connection.*

## Register an app

An administrator sets this up once for each additional client. Registration lets the app ask people for access. Each person chooses whether to grant it.

1. Open **Settings → OAuth clients** and select **Register client**. If prompted, sign in again and repeat the action within five minutes.
2. Choose a recognizable **Client name**. For **Client type**, choose **Public** for an installed app or **Confidential** for a server that can keep a secret. A public client still needs your consent.
3. Enter the **Redirect URI** supplied by the app. This is its exact callback address. Use HTTPS for a hosted app. An installed public app can use the local address shown here. If its registered address omits the port, the app can choose a temporary port each time it connects. Copy the path exactly.
4. Under **Permissions**, select the most the app may request. For this example, select **Browse folders and titles** and **Save versions**. Choose **Register client**.

![Register client dialog with Observation assistant, public client type, redirect address and version permissions.](images/oauth/register.png)

*Enter the name (1), choose the type (2), check the callback (3) and permission limits (4), then register the client (5).*

Copy the **Client ID** into the app's OAuth settings. A confidential client also receives a **Client secret** once. Store that secret securely on the server before selecting **Done**. Keep it out of chat, page files and screenshots.

![Confirmation for the public Observation assistant client with its Client ID and Done button.](images/oauth/registered.png)

*Use this client ID (1) in the app. Close the result with Done (2).*

## Disable a client for everyone

In **Settings → OAuth clients**, find the client by name and ID. Choose **Disable**. Review how many connections are affected and select **Disable client**. Pages ends the client's existing connections and pending consent requests. Versions saved through those active connections can no longer be activated for the first time. Existing active versions stay in place. Choosing **Enable** later lets people start new connections. Everyone must approve access again.

![Administrator confirmation to disable Observation assistant and end its active connections.](images/oauth/disable.png)

*Check the impact before selecting Disable client (1).*

To change a callback, adjust the permission limit or replace a lost secret, register a new client and disable the old one. If a secret may have leaked, disable the affected client immediately.

## If you cannot connect

- **The request expired or you denied it.** Start again from the app. Keep the new browser tab open until you finish.
- **The app is unknown or the callback does not match.** Check its client ID, exact redirect address and enabled status with your administrator.
- **The project is missing.** Check your access in Pages first. If you can see the project there, disconnect and select it when you reconnect.
- **An operation timed out.** Before you retry, [check the original receipt](publishing.md#recover-after-a-timeout). Use the same operation ID for the same request.
- **The tool requires a manual credential.** An administrator can [allow API tokens](accounts.md#create-a-manual-api-token). They are off by default. OAuth works independently.
