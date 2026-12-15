# Pages — design and requirements

15 December 2026 · Product requirements

An agent saves an HTML page as an inactive version. You can preview it, make changes, choose the active version and decide who can see it. While reading, the page gets almost the entire window.

Start with the [end-to-end implementation plan](PLAN.md) for the branch sequence, engineering tasks, tests and completion criteria. This document describes the intended product. For the implemented service see the [user guide](docs/guide/start.md), [operating instructions](docs/operators/installation.md) and [migrations](migrations/). The [reference SQL](design/schema.sql) records the original design exercise.

[Browse and search](#reading-and-browsing) · [Projects and sharing](#projects-people-and-links) · [Versions](#versions-and-activation) · [Architecture](#architecture) · [Delivery](#implementation-order-and-acceptance) · [Decisions](#decisions-to-review)

## Direction

| Requirement | Proposed starting point |
| --- | --- |
| Self-hosted, agent-friendly publishing | One Pages service for the web app, HTTP API, CLI and MCP tools. Borrow the simple publish-and-open workflow from ChatGPT Sites. |
| Interactive documents, reports and small browser tools | A single HTML file or a directory of HTML, CSS, JavaScript and assets. No required framework, build step, server code or dependency installation. |
| Human control of agent changes | Every agent write saves a version. A person activates it by default. An Owner can allow a separate agent activation on selected content. |
| Personal first, ready for teams | Default to [single-user mode](design/access.md#single-user-mode). Sign in as the local owner and open **My pages**. Enable multiple users later without moving content or changing links. |
| Microsoft Entra | Graph is optional. Use groups reported at Microsoft sign-in when Graph is off, or refresh with application credentials when it is on. [Timing and provisioning settings](design/access.md#microsoft-settings) control when access is reevaluated. Pages never requests Microsoft offline access. |
| Lightweight reading experience | Keep the mockup's look. Allow full navigation with the sidebar hidden. Include a sidebar title filter and indexed library search from the first prototype. |
| Durable state | PostgreSQL 16+ from the first build. Keep immutable versions, private drafts, active pointers, activation history, access and audit together. |
| Agent authorization | Pages issues OAuth access tokens for REST and MCP. Each person chooses projects and permissions. Administrators register clients. Personal API tokens are off by default. |
| Documentation | Keep the README short and useful for getting started. Ship a complete task-based user guide with annotated screenshots. Keep detailed operator, reference and design material in dedicated documents. |

### Implementation guides

| Guide | Decisions and contracts |
| --- | --- |
| [Implementation plan](PLAN.md) · [Interface contracts](design/interfaces.md) | One branch stack, code boundaries, routes, operations, production schema, verification and delivery |
| [README and illustrated user guide](design/documentation.md) | Task coverage, step-by-step instructions, numbered screenshots, capture workflow and acceptance checks |
| [Identity, permissions and Microsoft Entra](design/access.md) | Roles, inherited access, group membership, local sign-in, Microsoft registration, directory refresh, sharing and offboarding |
| [Publishing, MCP and OAuth](design/publishing.md) | Package format, API and tool contracts, version and activation rules, retries, [client registration](docs/operators/oauth.md) and viewer isolation |
| [PostgreSQL and search](design/storage.md) · [Navigation performance](design/storage.md#navigation-and-caching) · [Reference schema](design/schema.sql) | Tables, invariants, transactions, indexed queries, operations and verification |
| [Reuse assessment](design/reuse.md) | Exact Dispatch and Inference references, candidate code and integration tests |

## Reading and browsing

### Two ways to navigate

**Main pane.** The library opens as a folder browser containing subfolders and pages. Clicking a folder opens it in the main pane. Clicking a page replaces the listing with its content. Each accessible folder in the top breadcrumb is clickable. From `Field guides / Through Webb’s eyes`, clicking **Field guides** returns to that folder's listing. The entire flow works with the sidebar closed.

**Sidebar.** Show a collapsible folder tree with the current page highlighted. Keep the tree, breadcrumb and main pane in sync. Pinning the sidebar reserves space for it. When unpinned, it slides over the page from the left edge and closes after selection or dismissal. A narrow activation strip is the proposed default. Support hover, click, touch and keyboard access. Keep an explicit Library button so discovery never depends on hover.

### Viewer

- Use the full available window height. Keep the compact toolbar and navigation in place while the published content scrolls independently. Long pages must reach the bottom of the window as it resizes.
- Show the path, version history, page actions and focus toggle in the toolbar. Focus mode hides the toolbar and tree, leaving a small control to restore navigation.
- Opening a panel, pinning the tree or changing focus mode must preserve the running page, form values, interactive state and reading position. Avoid reloading the viewer when the layout changes.
- Give pages and folders stable addresses. Browser Back and Forward should work across folder listings and pages. Restore the prior listing position and selection when returning from a page.

### Filter the tree or search the library

- **Sidebar title filter.** Put a small search field above the tree. Filter page and folder titles across the active project, including collapsed branches and items the browser has not fetched. Expand only authorized paths to matches. Highlight the matched text. Clearing the field or pressing Escape restores the previous expansion and scroll position. Typing never navigates or reloads an open page.
- **Library search.** A search action in the toolbar opens full results even with the tree hidden. Search all accessible projects and **Shared with me** by default. Offer current project, folder subtree, and page or folder filters. Show the title, item type, accessible path and last change. Open the selected page or folder and restore the query, scroll and selection on Back.
- **Match quality.** Case-insensitive exact, prefix, multiword, substring and approximate title matches, in that priority. Support short names such as `AI`. Search against the server index with stable pagination. Debounce typing, discard stale responses and distinguish empty, loading and unavailable states. Include **Recent**, **Drafts** and **Trash** as separate permission-filtered views.
- **Content search.** Provide **Include page text** when the administrator enables text indexing. Index visible static text from the active package only. Keep title results strongest. Show a short escaped excerpt for a body match. The [search plan](design/storage.md#title-filter-and-library-search) defines indexes and privacy checks.

### Organization and recovery

- Create folders and nested subfolders. Rename pages and folders. Move either by drag and drop or a **Move to folder** action.
- Confirm every move, showing the item and destination. Show changes to inherited access before committing. Reject cycles and destinations the caller cannot use.
- Ask for confirmation before deleting a page or folder. Show the scope of a folder operation, including its descendants.
- Delete moves the item or subtree to Trash. Hide it from normal browsing and search, deny viewing through existing links, and retain files and history for recovery.
- Restore to the original folder when available, otherwise let the user choose a destination. Recheck access and show the restored audience. Keep old link secrets revoked. Creating a fresh link is an explicit owner action.
- Include **Empty Trash** as the only permanent deletion action, disabled by default. Require fresh owner authentication, impact preview and explicit confirmation. Never automatically purge published work.


## Projects, people and links

**Single-user mode** opens directly into **My pages**. Keep folders, search, drafts, history, Trash, OAuth grants and activation settings. Omit the project switcher, **Shared with me**, people, groups, permissions and Microsoft setup. The owner previews and activates versions directly. View-only **Anyone with the link** sharing stays optional and off by default.

**Multi-user mode** adds the collaboration features below. It works with local accounts and groups alone. Microsoft sign-in and Graph remain optional. Enabling multiple users leaves the original library private and preserves any links the owner already shared.

Use **projects and groups together**. A project owns a tree, membership and a default audience. A group is a reusable set of users. An engineering group can be an Editor in one project and a Viewer in another. Personal use should feel like opening a library, with no project setup step.

- Every person has a private **My pages** project. Without a grant, only its owner can open the content. A personal project has no additional project members. Owners can share specific folders and pages.
- A shared project has one or more equal Owners and grants to people or groups. Only named people can be Owners. Membership edits must retain an active Owner. Project roles flow to its contents. Folder grants flow down the tree. A direct grant can share one page with someone outside the project through **Shared with me**. Hide inaccessible parents, siblings and project names.
- Use the highest applicable role and show each source of access. Removing one grant leaves independent grants intact. The roles are **Viewer** for reading, **Editor** for version management, activation and organization, and **Owner** for those rights plus access, policies, links and recovery. The [role matrix](design/access.md#authority) defines the precise boundaries.
- Keep personal material outside shared folders. A nested grant can add access. It cannot make a page private inside an already shared tree. Confirm audience changes on moves. A transfer between projects follows the stricter [owner confirmation and history rules](PLAN.md#moving-across-projects).

| What someone receives | Appears in their library | What opens the page |
| --- | --- | --- |
| Personal, no sharing | Owner only | Owner sign-in |
| Shared project, folder or page | Yes, within their grant | Sign-in and a current role |
| Restricted link | No additional listing | Link plus sign-in as a selected person or current member of a selected group |
| Anyone with the link | No additional listing | A valid link, including a forwarded copy, without sign-in |

**A link never grants browsing.** Both link types are view-only and apply to one page. A **Live** link follows the active version, including a rollback. A **Snapshot** stays on one version that has been active. Owners can revoke links or set expiry. Anonymous sharing starts disabled. Activation never creates a link. Viewers can read any files their browser receives, so packages must contain no secrets.

## Versions and activation

A page has a stable ID. It can have many immutable versions and at most one active version. A page without an active version appears in **Drafts** for its editors. It has no reader address, search result or sharing link until first activation. Its title is checked against visible siblings at that point.

| Action | What changes | Who can do it |
| --- | --- | --- |
| Save draft | Save an unnumbered working copy in the browser editor. Only its author can retrieve, preview or replace it. | Editor or Owner using a session |
| Save version | Allocate the next number and keep the files immutable. Readers see no change. | A person with edit access or a scoped agent with `submit` |
| Save and activate | Save a numbered version and make it active in one transaction. On conflict the private draft stays available. | A person with edit access |
| Activate | Switch the page to this version and record who acted and when. | A person with edit access, or an eligible agent in the limited case below |
| Discard | Close a working copy or a version that has never gone live. Keep allocated numbers reserved. | The author, or for a saved version also an Owner |
| Withdraw | Block files, history previews and snapshot delivery of an exposed package. | An Owner after checking the impact |

Editors and Owners can preview an inactive version, compare files against the current version and open full sources when the comparison is partial. A person can reactivate an earlier version after confirmation. Switching from v5 back to v2 adds a history event. The next save creates v6. The separate activation counter advances on every switch, so an intervening v2 → v5 → v2 still invalidates an old confirmation.

### Agent permissions

1. A connection chooses projects and scopes through OAuth or a personal API token if enabled. It acts with the current rights of the person behind the connection.
2. `create_page` and `create_version` return an inactive version and a `version_url`. A human can open that address or **Drafts → Inactive versions** to preview, edit a copy, activate or discard. No second reviewer is required.
3. With `source` and edit rights, an agent can `list_versions` and `read_page_files` by number, including versions made by someone else. Working copies and discarded content stay private. Withdrawn versions retain history metadata only.
4. `activate_version` is a separate write. The agent needs `submit` and `activate`, the same connection that saved the version, a current base and a policy allowing activation. Agents cannot roll a live page back, activate another connection’s work or change policy. A user can always choose a version manually with edit rights.

### Activation policy

Projects default to human activation. The nearest explicit setting on the page, a parent folder or the project applies. A person controls **My pages**, including when it contains shared items. In shared projects any Owner can set the policy, subject to the site administrator enabling team agent activation. Disabling the team switch suspends agent activation in all shared projects and leaves personal policy intact. Only an Owner can change inheritance or move content across policy boundaries. Recheck the current location and policy when activating.

See the [version walkthrough](docs/guide/versions.md), [agent reference](docs/reference/agents.md) and [write rules](design/publishing.md#versions-and-activation).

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
- **Agent access.** Pages serves OAuth metadata, authorization, token exchange and revocation on its management origin. Register public and confidential clients and require PKCE S256. Limit each grant to the consenting person’s selected projects and scopes. Pages checks current rights and activation policy on each operation.
- **Content.** Serve authenticated packages on a separate origin inside a sandboxed iframe. A short-lived grant pins one immutable package and checks access on every file request. Keep management cookies, tokens and APIs out of the page. External network access, persistent browser state and host integration require separate decisions.

## User guide and help

Readers should be able to complete a task without knowing how Pages is built. Provide an illustrated guide from first sign-in through editing, previewing, activating, sharing, administering and recovering content. Use real screenshots with numbered circles around controls, highlights around the relevant fields and captions explaining the expected result. Include alternatives for touch and keyboard use, missing permissions and common mistakes.

Make the guide available from the management app and the repository. Keep instructions usable without the images. The [documentation plan](design/documentation.md) includes an example version walkthrough and the required captures. Each feature includes its guide updates.

## Implementation order and acceptance

Follow the [full implementation plan](PLAN.md) in one stream. Each stack entry has a working acceptance check. Single-user and multi-user deployments are both supported in the finished application. The same final build must pass the integrated personal, team, OAuth and recovery scenarios.

| Branches | Cumulative scope |
| --- | --- |
| 01–04 | Repository and operations contract, PostgreSQL, local accounts, credential scopes, packages, HTTP API and CLI |
| 05–08 | Isolated browser, full-height navigation, indexed titles, Trash, activation, history, withdrawal and authenticated MCP |
| 09–12 | Shared projects, local groups, permissions, named and public links, Entra claims and Graph integration, OAuth client registration, user consent and revocation |
| 13–15 | Content search, full browser editor, cross-project transfer, owner recovery and controlled Empty Trash |
| 16 | One integrated release build, all configuration profiles, tested installation, upgrade and restore, verified README, illustrated user guide and operator reference |

## Evidence and references

- [Full-height interactive mockup](design/baselines/page-library-scroll.png) — self-contained photo essay with a comparison slider, camera switch, galaxy markers and zoom controls. Also includes the build planner, checklist and report. The sidebar, history and trash use sample state. The [finished viewer](docs/reader.png) adds clickable breadcrumbs, main-pane folder browsing, edge reveal and drag-and-drop confirmations. [Image credits](docs/reference/example.md).
- [Original navigation study](design/baselines/page-library.png) — the initial inline mockup. Chromium checks covered multiple screen sizes and the full-height correction. A separate two-origin experiment verified script and asset loading, state preservation while toggling navigation, and blocked access to the parent DOM and local storage. Neither mockup implements the proposed security boundary.
- **Executor** — keep the [local checkout](https://github.com/UsefulSoftwareCo/executor/blob/39fbe4c1bf87/README.md) as a reference. The [v1 gallery](https://github.com/UsefulSoftwareCo/executor/blob/5d84c58647e3544b28347e23ac4a7b8a72c8f722/packages/react/src/pages/artifacts.tsx) fits agent-created content, but [saving replaces JSX without history](https://github.com/UsefulSoftwareCo/executor/blob/5d84c58647e3544b28347e23ac4a7b8a72c8f722/packages/core/sdk/src/artifact.ts#L144-L145). The reviewed v2 commit `39fbe4c1bf87` supports [prebuilt pages](https://github.com/UsefulSoftwareCo/executor/blob/39fbe4c1bf87/packages/apps-next/skills/app-authoring/page.md) and [version activation](https://github.com/UsefulSoftwareCo/executor/blob/39fbe4c1bf87/apps/docs/content/apps/versions.md). It still requires an [application entry point](https://github.com/UsefulSoftwareCo/executor/blob/39fbe4c1bf87/packages/apps-host/src/worker/build.ts#L641-L645) and [restricts cross-origin framing](https://github.com/UsefulSoftwareCo/executor/blob/39fbe4c1bf87/packages/apps-host/src/node/forward.ts#L83-L94). Build Pages independently. This assessment came from source review.

## Decisions to review

The following choices are reflected in the first build. See [versions and activation](docs/guide/versions.md), [sharing](docs/guide/sharing.md) and [site settings](docs/guide/accounts.md).

1. A person can activate a saved version without a separate approval. Agent activation needs the optional scope and an effective policy that allows it. A separate fresh sign-in protects sensitive administrative and ownership changes.
2. Public links start disabled. The UI suggests a snapshot with a 30-day expiry. Owners can explicitly choose **Live** or no expiry. The server requires both fields in the preview and checks the same choice at confirmation. There is no hard expiry cap.
3. Trash has no automatic retention limit. Permanent removal requires site enablement and an owner decision. An independent operator approves recovery of a departed owner’s project.
4. Title search is always on. Text indexing is opt-in. The [package limits](docs/reference/packages.md) can be lowered in installation settings.
5. OAuth works for a local owner without Microsoft setup. Entra sign-in and Graph synchronization are separate choices. Administrators can enable personal API tokens for clients that require them.
