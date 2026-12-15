# Publish a file or a folder

Use the editor to upload files yourself, or let an agent submit the same files from your computer. You need Contributor access or higher at the destination. A Manager or Owner can publish a submission that requires review.

Start with one HTML file or a folder containing `index.html`. Keep CSS, images, JavaScript and data in the folder and link to them with relative paths such as `./stars.js`. Remove secrets and private notes. Readers can inspect the files they receive. A package can contain up to 256 files, 10 MiB each and 25 MiB in total.

## Upload from the browser

1. Open **My pages** and choose the destination, such as **Field guides**. Choose **New page** and enter a page title.
2. For a single document, select the starter `index.html` and choose **Replace file**. For a complete folder, choose **Import folder** in the Files panel. Confirm replacement of the starter file when prompted. Check that every asset appears.
3. Enter a change summary. Select **Preview** to save a private draft and try its links and controls. Read any warnings. Network form submissions are blocked. A calculator can handle its form locally in JavaScript.

![Page editor showing the title and imported HTML, JavaScript, data, image and stylesheet files](images/publishing/folder.png)
*1. Name the page as it should appear in the library. 2. Import a folder and check the files listed beneath it. 3. Preview the package before requesting review.*

Use Tab and Enter to reach and activate the file buttons. Press Ctrl+S or Command+S to save your draft. On a phone, choose **Add files** for individual assets if your file picker lacks folder selection. Check nested paths before uploading.

4. Close the preview. Choose **Request review**, then **Submit for review**. Choose **Cancel** to continue editing privately.

![Request review dialog with Cancel and Submit for review actions](images/publishing/submit.png)
*1. Submit for review lets reviewers inspect your saved files. Cancelling keeps the draft private.*

Open **Drafts** to check progress. A new page appears in the library after publication. For an update, readers keep the current version until someone publishes the proposal.

## Publish with the Pages CLI

Replace the example origin with the address where you sign in. This example assumes a Unix shell, an existing **Field guides** folder and permission to publish a private page immediately. If you want a reviewer for every submission, use [the default login permissions](oauth.md#sign-in-from-the-command-line) instead.

```sh
export PAGES_URL=https://pages.example.org
pages login --scope browse,submit,publish
```

In your browser, check that **Pages CLI** is requesting the permissions you chose. Select the destination project and choose **Allow access**. Return to your terminal and verify the folder before you publish.

```sh
pages projects
pages list --folder "/Field guides"
pages publish ./field-guide --folder "/Field guides" --name "Night sky atlas" --json
```

You can supply `./report.html` in place of `./field-guide`. To guarantee human review, add `--draft-only`. Keep the returned `page_id`, `submission_id` and `operation_id`. Check `status` even if the command succeeds.

- **published** means a revision is live. Open `viewer_url` to see it. This link still checks the viewer’s access.
- **pending** means the draft is saved for review. Open `review_url` or give that URL to a reviewer. Check `live_revision` to see which version readers can access.

To update, set `PAGE_ID` to the returned page ID. Read the current `live_no` first. This example assumes it is 1.

```sh
pages get --page "$PAGE_ID"
pages publish ./field-guide --page "$PAGE_ID" --expected-revision 1 \
  --message "Review the calculator before the next observing session" --json
```

Include every file you intend to keep. After a revision conflict, compare your changes with the latest version before preparing a new submission. If the page is still awaiting its first publication, use `--expected-revision none`.

![Review page opened from a CLI receipt showing a pending proposal based on version one and a private audience](images/publishing/receipt.png)
*1. Pending means v1 remains live. 2. Check the author, client and base revision. 3. Check the people and links affected before publishing.*

## Connect an MCP client

Choose a client that supports Streamable HTTP. Enter your Pages address followed by `/mcp`. Choose protocol `2025-11-25` where the client asks. [Connect the app with OAuth](oauth.md) and allow it to browse and submit drafts in the project you need.

1. Connect and list tools. Run `list_projects`, then `list_items` using the returned `project_id` to find the destination.
2. Ask the agent to call `create_page` with a fresh UUID in `operation_id`, the project ID, title, complete files and `draft_only: true`. For a folder add its ID as `parent_id`. For a large local directory, use the CLI.
3. Open the `review_url` in the returned `structuredContent`. If the tool reports an error, check the app’s projects and permissions before retrying.

## Send an HTTP request

An OAuth client for the HTTP API requests your Pages address followed by `/api/v1` as its resource. An MCP connection is limited to `/mcp`.

For a shell script, you can use an [optional manual API token](accounts.md#create-a-manual-api-token) with **Browse folders and titles** and **Submit drafts**. Save it in a private file readable only by your account. This example needs `curl` and Python 3. Set `PROJECT_ID` to the UUID from `pages projects`. Keep the operation ID until you have checked the result.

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
data = "{\"operation_id\":\"$OPERATION_ID\",\"project_id\":\"$PROJECT_ID\",\"title\":\"Observation notes\",\"draft_only\":true,\"files\":[{\"path\":\"index.html\",\"text\":\"<h1>Observation notes</h1>\"}]}"
EOF
```

The response should say `pending`. Open its review link while signed in. When you finish using the token, run `unset PAGES_TOKEN_FILE` to use your CLI login again.

## Recover after a timeout

Check the original receipt before resending anything. Set `OPERATION_ID` to the UUID printed by the CLI or issued by your client. Set `SUBMISSION_ID` to the submission UUID from the receipt.

```sh
pages receipt --operation "$OPERATION_ID" --json
pages status --submission "$SUBMISSION_ID" --json
```

The receipt records the original outcome. Status shows what happened later. MCP offers `get_operation` and `get_submission` for the same checks. If the receipt is missing, confirm the same account, project and permissions. Once those are correct, repeat the identical request with `--operation-id "$OPERATION_ID"`. A changed request needs a new ID after the earlier outcome is known.
