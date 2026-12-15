# Create a page from a file or folder

Use the browser, CLI, MCP or HTTP to send a complete page. You need Editor or Owner access at the destination. **An agent always saves an inactive version first.** An editor can preview it, compare the files and decide when to activate it. A separate permission lets an agent request activation in locations you choose.

Start with one HTML file or a folder containing `index.html`. Keep CSS, images, JavaScript and data in the folder. Use relative paths such as `./stars.js`. Remove secrets and private notes. Readers can inspect every file in the package. You can include up to 256 files, 10 MiB each and 25 MiB in total.

## Upload from the browser

1. Open **My pages** and choose a destination, such as **Field guides**. Choose **New page** and enter a title.
2. For one HTML document, select the starter `index.html` and choose **Replace file**. For a folder, choose **Import folder** in the Files panel. Confirm replacement of the starter file when prompted. Check that every asset appears.
3. Enter a change summary. Choose **Preview** to save a private draft and try the page. Read any warnings. Network form submissions are blocked. A calculator can handle its form locally in JavaScript.

![Page editor showing the title and imported HTML, JavaScript, data, image and stylesheet files.](images/publishing/folder.png)
*Name the page (1), import the folder (2), then try the package in Preview (3).*

Use Tab and Enter to reach and activate the file buttons. Press Ctrl+S or Command+S to save your draft. On a phone, choose **Add files** for individual assets if your file picker lacks folder selection. Check nested paths before uploading.

Close the preview. Choose **Save version** to leave the page inactive, or **Save and activate** to open a confirmation. Check the page, then choose **Save and activate** again to make this version available to readers. Choose **Cancel** to continue editing privately.

![Confirmation for saving and activating the imported Night sky workbook.](images/publishing/activate.png)
*Confirm Save and activate (1) to put the new page in the library.*

Use **Drafts → Inactive versions** to find a numbered version for later activation. Look under **My drafts** for your [private working copy](editing.md). Readers see no change until activation.

## Create and update a page from the CLI

Replace the example origin with the address where you sign in. This example assumes a Unix shell and an existing **Field guides** folder in your personal library. The `source` permission lets you inspect files and version history. For a client that only browses and saves, use the [default login permissions](oauth.md#sign-in-from-the-command-line).

```sh
export PAGES_URL=https://pages.example.org
pages login --scope browse,source,submit
pages projects
pages list --folder "/Field guides"
pages create-page ./field-guide --folder "/Field guides" --name "Night sky atlas" --json
```

At login, check that **Pages CLI** asks for the intended permissions and project, then choose **Allow access**. You can supply `./report.html` instead of `./field-guide` to send a single file.

Read the receipt and keep its `page_id`, `submission_id` and `operation_id`. A successful save returns `status: saved` and a `version_no`. For a new page, `active_version` and `viewer_url` are empty. Open the `version_url` in Pages and [activate v1](versions.md) when ready. Sharing the version address with another editor still requires that person to have access.

For an update, set `PAGE_ID` to the returned page ID. Read the current `active_version` first. This example assumes it is 1.

```sh
pages get --page "$PAGE_ID"
pages create-version ./field-guide --page "$PAGE_ID" --expected-active-version 1 \
  --message "Update the calculator heading for the next observing session" --json
pages list-versions --page "$PAGE_ID"
pages files --page "$PAGE_ID" --version 2
```

Include every file you intend to keep. If no version has ever been active, use `--expected-active-version none`. After a conflict, compare your changes with the active version before preparing another update. New saves receive new numbers even after a rollback.

![Inactive Night sky atlas version opened from a CLI receipt with its base and audience.](images/publishing/receipt.png)
*Inactive (1) leaves v1 active. Check who made the change and its base (2), then check the audience (3).*

## Let an agent activate a version

Skip this section to keep activation in the browser. Choose the smallest location that fits the task. The default is **People only**.

1. As Owner, open **Field guides → Folder actions → Agent activation**. Choose **People and authorized agents** and **Save policy**. Check [inheritance and exceptions](accounts.md#choose-where-an-agent-can-activate). In a shared project an [administrator must also allow agent activation](teams.md#allow-agent-activation-in-shared-projects).
2. Before creating the version, connect with both **Save versions** and **Activate own versions**. Use the same connection to save and activate. The agent needs Editor or Owner access to the page and access to its project.
3. Ask the agent to activate only the specific version you intended. This is a separate action every time.

![Field guides folder policy allowing authorized agents to activate their own versions.](images/publishing/policy.png)
*Choose who may activate within this folder (1), then save the choice (2).*

For example, to try this workflow instead of the update above, keep v1 active and use the following commands. Check the returned numbers before running the last line. This example assumes the saved version is v2 and the last activation number is 1.

```sh
pages login --scope browse,source,submit,activate
pages create-version ./field-guide --page "$PAGE_ID" --expected-active-version 1 --json
pages list-versions --page "$PAGE_ID"
pages activate-version --page "$PAGE_ID" --version 2 --expected-activation 1 --json
```

Use `version_no` for **which files** to activate. Use `activation_no` for **which change was last made**. Activating v2 and then going back to v1 results in activation number 3. Check for `status: active` and open `viewer_url`. If activation fails, check the policy, credential and current version. An agent can activate only its own new version based on the current activation. To roll back or inspect competing changes, open [version history](versions.md).

## Connect an MCP client

Choose a client that supports Streamable HTTP. Enter your Pages address followed by `/mcp`. Choose protocol `2025-11-25` where the client asks. [Connect the app with OAuth](oauth.md) and allow it to browse and save versions in the project you need.

1. List tools. Run `list_projects`, then `list_items` with the returned `project_id` to find the destination.
2. Ask the agent to call `create_page` with a fresh UUID in `operation_id`, the project ID, title and complete files. For a folder, add its ID as `parent_id`. For a large local directory, use the CLI.
3. Open the `version_url` in the returned `structuredContent`. To update the page, use `create_version` with the `page_id`, complete files and current active version number in `expected_active_version`. Use `null` for a page without an active version.
4. With permission to read source, use `list_versions` and `read_page_files` to check changes. If agent activation is allowed, `activate_version` takes `page_id`, `version_no`, `expected_activation` and a new `operation_id`.

## Send an HTTP request

An OAuth client for the HTTP API requests your Pages address followed by `/api/v1` as its resource. An MCP connection is limited to `/mcp`.

For a shell script, you can use an [optional manual API token](accounts.md#create-a-manual-api-token) with **Browse folders and titles** and **Save versions**. Save it in a private file readable only by your account. This example needs `curl` and Python 3. Set `PROJECT_ID` to the UUID from `pages projects`. Keep the operation ID until you have checked the result.

```sh
export PAGES_URL=https://pages.example.org
export PAGES_TOKEN_FILE="$HOME/.config/pages/token"
chmod 600 "$PAGES_TOKEN_FILE"
OPERATION_ID=$(python3 -c 'import uuid; print(uuid.uuid4())')
printf 'Operation %s\n' "$OPERATION_ID"
curl --silent --show-error --fail-with-body --config - <<EOF
url = "$PAGES_URL/api/v1/pages"
header = "Authorization: Bearer $(cat "$PAGES_TOKEN_FILE")"
header = "Content-Type: application/json"
data = "{\"operation_id\":\"$OPERATION_ID\",\"project_id\":\"$PROJECT_ID\",\"title\":\"Observation notes\",\"files\":[{\"path\":\"index.html\",\"text\":\"<h1>Observation notes</h1>\"}]}"
EOF
```

The response should say `saved`. Open its version link while signed in. When you finish using the token, run `unset PAGES_TOKEN_FILE` to use your CLI login again.

## Recover after a timeout

Check the original receipt before resending anything. Set `OPERATION_ID` to the UUID printed by the CLI or issued by your client. Set `SUBMISSION_ID` to the UUID from the version receipt.

```sh
pages receipt --operation "$OPERATION_ID" --json
pages status --submission "$SUBMISSION_ID" --json
```

The receipt records the original outcome. Status shows what happened later. A save receipt can still say `saved` after the version becomes `active`. MCP offers `get_operation` and `get_submission` for the same checks. If the receipt is missing, confirm the same account, project and permissions. Once those are correct, repeat the identical request with `--operation-id "$OPERATION_ID"`. A changed request needs a new ID after the earlier outcome is known.
