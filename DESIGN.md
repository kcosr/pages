# Pages — design and requirements

15 December 2026 · Product requirements

An agent submits a static web page and gets a stable address. A person can browse it, review changes, publish a revision and decide who can see it. While reading, the page gets almost the entire window.

Start with the [end-to-end implementation plan](PLAN.md) for the branch sequence, engineering tasks, tests and completion criteria. This document describes the intended product. For the implemented service see the [user guide](docs/guide/start.md), [operating instructions](docs/operators/installation.md) and [migrations](migrations/). The [reference SQL](design/schema.sql) records the original design exercise.

[Browse and search](#reading-and-browsing) · [Projects and sharing](#projects-people-and-links) · [Publishing](#agent-submissions-and-human-review) · [Architecture](#architecture) · [Delivery](#implementation-order-and-acceptance) · [Decisions](#decisions-to-review)

## Direction

| Requirement | Proposed starting point |
| --- | --- |
| Self-hosted, agent-friendly publishing | One Pages service for the web app, HTTP API, CLI and MCP tools. Borrow the simple publish-and-open workflow from ChatGPT Sites. |
| Interactive documents, reports and small browser tools | A single HTML file or a directory of HTML, CSS, JavaScript and assets. No required framework, build step, server code or dependency installation. |
| Human control of agent changes | Default to immediate publication for eligible new personal pages and human review of updates. Administrators control both cases. Direct publication to a wider audience needs extra authority. |
| Personal first, ready for teams | Default to [single-user mode](design/access.md#single-user-mode). Sign in as the local owner and open **My pages**. Enable multiple users later without moving content or changing links. |
| Microsoft Entra | Graph is optional. Use groups reported at Microsoft sign-in when Graph is off, or refresh with application credentials when it is on. [Timing and provisioning settings](design/access.md#microsoft-settings) control when access is reevaluated. Pages never requests Microsoft offline access. |
| Lightweight reading experience | Keep the mockup's look. Allow full navigation with the sidebar hidden. Include a sidebar title filter and indexed library search from the first prototype. |
| Durable state | PostgreSQL 16+ from the first build. Keep packages, drafts, publications, access and audit together. |
| Agent authorization | Pages issues OAuth access tokens for REST and MCP. Each person chooses projects and permissions. Administrators register clients. Personal API tokens are off by default. |
| Documentation | Keep the README short and useful for getting started. Ship a complete task-based user guide with annotated screenshots. Keep detailed operator, reference and design material in dedicated documents. |

### Implementation guides

| Guide | Decisions and contracts |
| --- | --- |
| [Implementation plan](PLAN.md) · [Interface contracts](design/interfaces.md) | One branch stack, code boundaries, routes, operations, production schema, verification and delivery |
| [README and illustrated user guide](design/documentation.md) | Task coverage, step-by-step instructions, numbered screenshots, capture workflow and acceptance checks |
| [Identity, permissions and Microsoft Entra](design/access.md) | Roles, inherited access, group membership, local sign-in, Microsoft registration, directory refresh, sharing and offboarding |
| [Publishing, MCP and OAuth](design/publishing.md) | Package format, API and tool contracts, draft state transitions, retries, [client registration](docs/operators/oauth.md) and viewer isolation |
| [PostgreSQL and search](design/storage.md) · [Navigation performance](design/storage.md#navigation-and-caching) · [Reference schema](design/schema.sql) | Tables, invariants, transactions, indexed queries, operations and verification |
| [Reuse assessment](design/reuse.md) | Exact Dispatch and Inference references, candidate code and integration tests |

## Reading and browsing

### Two ways to navigate

**Main pane.** The library opens as a folder browser containing subfolders and pages. Clicking a folder opens it in the main pane. Clicking a page replaces the listing with its content. Each accessible folder in the top breadcrumb is clickable. From `Field guides / Through Webb’s eyes`, clicking **Field guides** returns to that folder's listing. The entire flow works with the sidebar closed.

**Sidebar.** Show a collapsible folder tree with the current page highlighted. Keep the tree, breadcrumb and main pane in sync. Pinning the sidebar reserves space for it. When unpinned, it slides over the page from the left edge and closes after selection or dismissal. A narrow activation strip is the proposed default. Support hover, click, touch and keyboard access. Keep an explicit Library button so discovery never depends on hover.

### Viewer

- Use the full available window height. Keep the compact toolbar and navigation in place while the published content scrolls independently. Long pages must reach the bottom of the window as it resizes.
- Show the path, revision history, page actions and focus toggle in the toolbar. Focus mode hides the toolbar and tree, leaving a small control to restore navigation.
- Opening a panel, pinning the tree or changing focus mode must preserve the running page, form values, interactive state and reading position. Avoid reloading the viewer when the layout changes.
- Give pages and folders stable addresses. Browser Back and Forward should work across folder listings and pages. **Proposed** — restore the prior listing position and selection when returning from a page.

### Filter the tree or search the library

- **Sidebar title filter.** Put a small search field above the tree. Filter page and folder titles across the active project, including collapsed branches and items the browser has not fetched. Expand only authorized paths to matches. Highlight the matched text. Clearing the field or pressing Escape restores the previous expansion and scroll position. Typing never navigates or reloads an open page.
- **Library search.** A search action in the toolbar opens full results even with the tree hidden. Search all accessible projects and **Shared with me** by default. Offer current project, folder subtree, and page or folder filters. Show the title, item type, accessible path and last change. Open the selected page or folder and restore the query, scroll and selection on Back.
- **Match quality.** Case-insensitive exact, prefix, multiword, substring and approximate title matches, in that priority. Support short names such as `AI`. Search against the server index with stable pagination. Debounce typing, discard stale responses and distinguish empty, loading and unavailable states. Include **Recent**, **Drafts** and **Trash** as separate permission-filtered views.
- **Content search.** Provide **Include page text** when the administrator enables text indexing. Index visible static text from the current published package only. Keep title results strongest. Show a short escaped excerpt for a body match. The [search plan](design/storage.md#title-filter-and-library-search) defines indexes and privacy checks.

### Organization and recovery

- Create folders and nested subfolders. Rename pages and folders. Move either by drag and drop or a **Move to folder** action.
- Confirm every move, showing the item and destination. Show changes to inherited access before committing. Reject cycles and destinations the caller cannot use.
- Ask for confirmation before deleting a page or folder. Show the scope of a folder operation, including its descendants.
- Delete moves the item or subtree to Trash. Hide it from normal browsing and search, deny viewing through existing links, and retain files and history for recovery.
- **Proposed** — restore to the original folder when available, otherwise let the user choose a destination. Recheck access and show the restored audience. Keep old link secrets revoked. Creating a fresh link is an explicit owner action.
- **Proposed** — include **Empty Trash** as the only permanent deletion action, disabled by default. Require fresh owner authentication, impact preview and explicit confirmation. Never automatically purge published work.


## Projects, people and links

**Single-user mode** opens directly into **My pages**. Keep folders, search, drafts, history, Trash, OAuth grants and publishing settings. Omit the project switcher, **Shared with me**, people, groups, permissions and Microsoft setup. The owner can review their own agent's submissions. View-only **Anyone with the link** sharing stays optional and off by default.

**Multi-user mode** adds the collaboration features below. It works with local accounts and groups alone. Microsoft sign-in and Graph remain optional. Enabling multiple users leaves the original library private and preserves any links the owner already shared.

Use **projects and groups together**. A project owns a tree, membership and a default audience. A group is a reusable set of users. An engineering group can be a contributor in one project and a viewer in another. Personal use should feel like opening a library, with no project setup step.

- Every person has a private **My pages** project. Without a grant, only its owner can open the content. A personal project has no additional project members. Owners can share specific folders and pages.
- A shared project has a named owner and grants to people or groups. Project roles flow to its contents. Folder grants flow down the tree. A direct grant can share one page with someone outside the project through **Shared with me**. Hide inaccessible parents, siblings and project names.
- Use the highest applicable role and show each source of access. Removing one grant leaves independent grants intact. The proposed roles are **Viewer** for reading, **Contributor** for preparing drafts, **Manager** for publishing and organizing, and **Owner** for access, links and recovery. The [role matrix](design/access.md#authority) defines the precise boundaries.
- Keep personal material outside shared folders. A nested grant can add access. It cannot make a page private inside an already shared tree. Confirm audience changes on moves. A transfer between projects follows the stricter [owner confirmation and history rules](PLAN.md#moving-across-projects).

| What someone receives | Appears in their library | What opens the page |
| --- | --- | --- |
| Personal, no sharing | Owner only | Owner sign-in |
| Shared project, folder or page | Yes, within their grant | Sign-in and a current role |
| Restricted link | No additional listing | Link plus sign-in as a selected person or current member of a selected group |
| Anyone with the link | No additional listing | A valid link, including a forwarded copy, without sign-in |

**A link never grants browsing.** Both link types are view-only and apply to one page. A **Live** link follows the latest publication. A **Snapshot** stays on one published revision. Owners can revoke links or set expiry. Anonymous sharing starts disabled. Publish never creates a link. Viewers can read any files their browser receives, so packages must contain no secrets.

## Agent submissions and human review

A **page** keeps its ID, title and stable URL across moves and revisions. A **submission** records one attempt to publish an immutable package. An agent’s pending submission is a **draft** ready for review. A browser editor can also save a private working draft that nobody can publish until its author requests review. Only a successful publication takes a **revision number**. The live page, its links and search results continue to use the last published revision during review.

### Administrator setting

Use two checkboxes under **Settings → Agent publishing**. Require human publication for **new pages** and for **updates**. The table assumes an agent already has direct publishing rights at the destination. Contributors and draft-only credentials always submit drafts.

| Require review on new | Require review on update | New page | Change to an existing page |
| --- | --- | --- | --- |
| Off | **On** | Publish v1 | Draft for review **(proposed default)** |
| On | Off | Draft for review | Publish next revision |
| On | On | Draft for review | Draft for review |
| Off | Off | Publish v1 | Publish next revision |

**Audience safeguard, proposed.** A normal publish token can go live only in its holder's private space when no one else has access. A shared project, an inherited or direct grant to anyone else, or a live link requires human review unless the token was deliberately granted **Publish to shared audiences**. That extra scope never bypasses either administrator switch. This prevents an agent from evading review by putting a new page beside an existing shared page.

Classify the operation on the server. An existing ID is an update, including a restore. A page awaiting its first publication stays under review even if an agent resubmits it. A name collision never replaces another page. Changing the settings cannot release queued drafts. Apply these rules to every automation credential, across REST, CLI and MCP.

### Example

```sh
pages publish ./build-planner --name "Build planner" --folder "/Engineering"
pages publish ./build-planner --page 936c717c-c2fa-41d8-931a-c9ae3966fe91 \
  --expected-revision 1 --message "Add parallel job visualization"
```

1. Under the default policy, an authorized agent receives a stable page URL and v1 for the first command. The update returns **Pending review**, its submission ID and a review URL. The agent can finish immediately. No approval popup or waiting connection is needed.
2. **Drafts** lists work awaiting the user. Show a badge on the page for eligible reviewers. The review screen shows the author and credential, base revision, message, added, changed and removed files, a bounded source diff, an isolated preview and the affected audience, including live links. The preview runs draft JavaScript only on the separate content host.
3. A signed-in Manager or Owner can **Publish** that exact submission or **Reject** with a reason. Recheck the live revision and access before committing. If another change won, keep the work available for comparison and require a fresh submission against the new base. Never silently overwrite.
4. The person sees the resulting live URL and revision. The agent can query status. Show who submitted and who published in history. An open viewer can offer **New version available** without discarding form state. A snapshot link stays put.

Authorized readers of history can preview older revisions. Restoring v3 while v7 is current creates v8 on publication. The browser editor opens the package, supports text changes and asset replacement, and saves immutable drafts through the same submission model. A contributor can request review. Publishing from the editor uses the same review screen and conditional operation.

**Emergency withdrawal.** An owner can block an unsafe package across live, history and snapshot views without deleting the record. Withdrawn content cannot be restored. If the current revision is affected, show an unavailable page until a person publishes a clean replacement. Rotate any exposed secrets immediately.

## Architecture

```text
Browser ── session ── UI and consent ──────────┐
CLI and REST clients ─────────────── /api/v1 ──┤
MCP clients ─────────────────────────── /mcp ──┤
                                              ▼
                 Pages application operations and authorization
                           │                    │
                       PostgreSQL       isolated content host
```

- **Service.** Rust, Tokio, Axum and SQLx. Embed the management assets in one executable. Keep one typed operation layer. Clients supply credentials and requests. Pages checks authority, validates packages and commits changes with their audit records. Only service operations and explicit database administration touch PostgreSQL.
- **Management UI.** React, TypeScript and Vite. The mockups use custom HTML, CSS and JavaScript. Keep their viewer, typography, compact toolbar and navigation. Evaluate [workbench-ui](https://github.com/kcosr/workbench-ui) selectively for menus, dialogs, focus handling and notifications. Change reusable controls in the kit, then vendor with `scripts/vendor.mjs`. Published pages stay framework-independent.
- **Navigation performance.** Keep the frame and navigation state in the browser. Read one folder at a time with its permitted path and children. Check permissions in PostgreSQL on every protected request. The [50,000-page experiment](design/storage.md#navigation-experiment) supports checking access alongside each content query.
- **Agent access.** Pages serves OAuth metadata, authorization, token exchange and revocation on its management origin. Register public and confidential clients and require PKCE S256. Limit each grant to the consenting person’s selected projects and scopes. Pages checks current rights and publishing policy on each operation.
- **Content.** Serve authenticated packages on a separate origin inside a sandboxed iframe. A short-lived grant pins one immutable package and checks access on every file request. Keep management cookies, tokens and APIs out of the page. External network access, persistent browser state and host integration require separate decisions.

## User guide and help

Readers should be able to complete a task without knowing how Pages is built. Provide an illustrated guide from first sign-in through publishing, editing, reviewing, sharing, administering and recovering content. Use real screenshots with numbered circles around controls, highlights around the relevant fields and captions explaining the expected result. Include alternatives for touch and keyboard use, missing permissions and common mistakes.

Make the guide available from the management app and the repository. Keep instructions usable without the images. The [documentation plan](design/documentation.md) includes an example review walkthrough and the required captures. Each feature includes its guide updates.

## Implementation order and acceptance

Follow the [full implementation plan](PLAN.md) in one stream. Each stack entry has a working acceptance check. Single-user and multi-user deployments are both supported in the finished application. The same final build must pass the integrated personal, team, OAuth and recovery scenarios.

| Branches | Cumulative scope |
| --- | --- |
| 01–04 | Repository and operations contract, PostgreSQL, local accounts, credential scopes, packages, HTTP API and CLI |
| 05–08 | Isolated browser, full-height navigation, indexed titles, Trash, review workflow, history, withdrawal and authenticated MCP |
| 09–12 | Shared projects, local groups, permissions, named and public links, Entra claims and Graph integration, OAuth client registration, user consent and revocation |
| 13–15 | Content search, full browser editor, cross-project transfer, owner recovery and controlled Empty Trash |
| 16 | One integrated release build, all configuration profiles, tested installation, upgrade and restore, verified README, illustrated user guide and operator reference |

## Evidence and references

- [Full-height interactive mockup](design/baselines/page-library-scroll.png) — self-contained photo essay with a comparison slider, camera switch, galaxy markers and zoom controls. Also includes the build planner, checklist and report. The sidebar, history and trash use sample state. The [finished viewer](docs/reader.png) adds clickable breadcrumbs, main-pane folder browsing, edge reveal and drag-and-drop confirmations. [Image credits](docs/reference/example.md).
- [Original navigation study](design/baselines/page-library.png) — the initial inline mockup. Chromium checks covered multiple screen sizes and the full-height correction. A separate two-origin experiment verified script and asset loading, state preservation while toggling navigation, and blocked access to the parent DOM and local storage. Neither mockup implements the proposed security boundary.
- **Executor** — keep the [local checkout](https://github.com/UsefulSoftwareCo/executor/blob/39fbe4c1bf87/README.md) as a reference. The [v1 gallery](https://github.com/UsefulSoftwareCo/executor/blob/5d84c58647e3544b28347e23ac4a7b8a72c8f722/packages/react/src/pages/artifacts.tsx) fits agent-created content, but [saving replaces JSX without history](https://github.com/UsefulSoftwareCo/executor/blob/5d84c58647e3544b28347e23ac4a7b8a72c8f722/packages/core/sdk/src/artifact.ts#L144-L145). The reviewed v2 commit `39fbe4c1bf87` supports [prebuilt pages](https://github.com/UsefulSoftwareCo/executor/blob/39fbe4c1bf87/packages/apps-next/skills/app-authoring/page.md) and [version activation](https://github.com/UsefulSoftwareCo/executor/blob/39fbe4c1bf87/apps/docs/content/apps/versions.md). It still requires an [application entry point](https://github.com/UsefulSoftwareCo/executor/blob/39fbe4c1bf87/packages/apps-host/src/worker/build.ts#L641-L645) and [restricts cross-origin framing](https://github.com/UsefulSoftwareCo/executor/blob/39fbe4c1bf87/packages/apps-host/src/node/forward.ts#L83-L94). Build Pages independently. This assessment came from source review.

## Decisions to review

The following choices are reflected in the first build. See [review and publication](docs/guide/review.md), [sharing](docs/guide/sharing.md) and [site settings](docs/guide/accounts.md).

1. A person confirms a publication against the current audience and revision in a signed-in session. Publishing to a shared audience through an agent requires an additional scope. A separate fresh sign-in protects sensitive administrative and ownership changes.
2. Public links start disabled. The UI suggests a snapshot with a 30-day expiry. Owners can explicitly choose **Live** or no expiry. The server requires both fields in the preview and checks the same choice at confirmation. There is no hard expiry cap.
3. Trash has no automatic retention limit. Permanent removal requires site enablement and an owner decision. An independent operator approves recovery of a departed owner’s project.
4. Title search is always on. Text indexing is opt-in. The [package limits](docs/reference/packages.md) can be lowered in installation settings.
5. OAuth works for a local owner without Microsoft setup. Entra sign-in and Graph synchronization are separate choices. Administrators can enable personal API tokens for clients that require them.
