# Connect through Agent Access Broker

Use this route when your organization manages agent access through Broker. Your agent calls Broker, which checks the requested action and forwards approved requests to Pages with your personal Pages token. Pages checks that token and your permissions. The connection starts at the agent. Pages only receives requests from Broker.

Your administrator must have registered Pages in Broker and allowed your account to use it. You need the `pages` and `agent-access` commands and a personal Broker configuration.

## Connect your Pages account

1. In Pages, open the management menu and choose **Account and tokens → New token**. Use a descriptive name, such as **Observation assistant**.
2. Choose **Broker** as the route and set an expiry. Leave **Discovery only** unchecked if it appears. That option is for administrators importing the tool list.
3. Select only the projects your assistant needs. In a personal library, Pages selects **My pages**. Choose **Browse folders and titles** and **Submit drafts**.

![Create agent token with the Broker route selected and permission to submit drafts](images/broker/route.png)
*1. Choose Broker so the credential works on the managed route. 2. Submit drafts allows review requests. Leave both immediate publishing options off for this example.*

4. Choose **Create token**. Copy the value into the personal Pages connection in Broker’s credentials screen and save it. Pages shows this value once. Keep it out of commands and agent prompts.
5. In Pages, choose **Done** and check the token name, route, selected projects, permissions and expiry. Choose **Test connection** beside this new token.

![Account listing for Observation assistant with its broker route, project, permissions and expiry](images/broker/connection.png)
*Find the personal credential by name (1) and open its connection test (2).*

Use Tab and Space to toggle permissions. On a phone, scroll through the entire permission list before creating a token.

## Verify your agent’s route

Select **Copy** in the test dialog. The command contains a public token ID. Your Pages credential stays in Broker. Give the CLI the path to your personal `agent-access` configuration. In a Unix shell, clear any direct Pages settings first.

![Test connection dialog with the managed check command and Copy button marked.](images/broker/test.png)

*Check that the command uses the Broker route (1), then copy it (2).*

```sh
unset PAGES_URL PAGES_TOKEN PAGES_TOKEN_FILE PAGES_PROFILE
export PAGES_VIA=broker
export PAGES_BROKER_CONFIG="$HOME/.config/agent-access/client.toml"
```

Run the copied `pages check-connection` command here. It calls `check_connection` through Broker and checks the credential ID against the one you selected. Expect `"verified": true` and `"ingress": "broker"`. If the previous credential is still active in Broker, this test fails. Check the saved personal connection and the tool grant before revoking the old token. Choose **Done** in Pages when finished.

Next, check the agent's access to your project and folder.

```sh
pages projects --json
pages list --folder "/Field guides" --json
```

Check for **Broker request** IDs in the diagnostics and confirm the expected project and folder. If the folder does not exist, choose an accessible folder or omit `--folder` to use the root of **My pages**.

For a managed MCP client, connect to the Broker address ending in `/mcp/pages` using your Broker credentials. A client that starts a local process can use `agent-access --config "$PAGES_BROKER_CONFIG" mcp serve --service pages`. Check which tools were granted before asking the agent to submit a page.

## Submit and verify a draft

Prepare a folder named `log` with `index.html` and any assets it references. For the example, include the observation times and check that no private files are in the folder.

```sh
pages publish ./log --name "Observation log" --folder "/Field guides" \
  --message "Check the observation times" --draft-only --json
```

The receipt should show `status` as `pending`. Keep the operation and submission IDs. Open `review_url` from the receipt in your signed-in browser. Confirm your name, token label and change summary.

![Pending observation log showing the named agent credential, first publication and private audience](images/broker/proposal.png)
*1. The proposal is pending. 2. Ada submitted it through Observation assistant. 3. Confirm the audience before a reviewer publishes.*

To check what happened later, set the variables below to the IDs from the receipt and keep the managed route selected.

```sh
pages receipt --operation "$OPERATION_ID" --json
pages status --submission "$SUBMISSION_ID" --json
```

The first command recovers the original receipt. The second returns the current review status. A successful Broker call alone cannot tell you whether readers have a new version.

## Resolve a problem

- **No personal credential or verification failed.** Check that your Pages token uses the Broker route, is unexpired and includes the project. If needed, create a replacement, store and verify it in Broker, then revoke the old token.
- **An action was denied.** Provide the Broker request ID and action name to your administrator. Large folders also need permission for all upload actions. Never send the token with a support request.
- **Connection lost.** Check the original operation ID through Broker before retrying. If the operation has no receipt and your access is intact, retry the identical command with `--operation-id "$OPERATION_ID"`. Stay on the managed route. If Broker is unavailable, wait for service to resume.
- **A draft did not go live.** Check the status, then ask a Manager or Owner to open the review link. See [Publish a file or a folder](publishing.md) for revision checks and complete-package updates.
