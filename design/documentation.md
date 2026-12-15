# README and illustrated user guide

[Product design](../DESIGN.md) · [Implementation plan](../PLAN.md)

The guide is part of the finished application. Someone opening Pages for the first time should be able to find a task, see exactly where to click, follow it to a visible result and recover if their screen looks different. Capture the implemented application with realistic sample data. The current mockups establish the visual direction only.

## What belongs where

| Location | What readers should find |
| --- | --- |
| `README.md` | A short introduction, one representative product image, key capabilities, prerequisites, one verified quick start, and clear links for users, administrators and developers |
| `docs/guide/` | Illustrated walkthroughs grouped by task, from opening the first page to activating versions, sharing, managing access and recovering work |
| `docs/operators/` | Single-user setup, owner password recovery, enabling multiple users, PostgreSQL, origin and TLS setup, Entra registration, OAuth client registration and revocation, operation, backup, restore, incident response and upgrades |
| `docs/reference/` | Supported package features and limits, CLI examples, HTTP and MCP contracts, configuration, roles, error codes and troubleshooting |
| `DESIGN.md` and `design/` | Requirements, implementation choices, database model, security boundaries and tradeoffs |
| `PLAN.md` | Implementation sequence, review checkpoints and acceptance criteria |

Keep the root README useful on a first visit. Lead with the problem Pages solves and what happens when someone publishes. Give an existing user an immediate link to **Open your first page** and an installer a short path to a working instance. Show one small publish example with the expected outcome. Link deeper for full platform setup, policy combinations and internals. Replace the current planning status and local demo directions with tested product instructions as the application becomes available.

## How people reach the guide

Write the guide once in Markdown with relative links and versioned, annotated images. Render it on GitHub and bundle the same material with the application. Put **Help** in the management menu and add contextual links near complicated decisions such as sharing and moving a folder. Keep the viewer toolbar compact. A help visit should preserve the current page, scroll position and unsaved editor work.

Offer a task index, searchable titles and keywords, stable links to articles, related tasks and a keyboard-accessible enlarged image view. Use trusted bundled material. Keep help separate from published user packages, library search and sharing permissions. A recipient of an unlisted page should see no new management controls. Reading help must work without access to the private GitHub repository.

## Walkthrough coverage

Use one consistent sample library across chapters. Follow **My pages → Field guides → Through Webb’s eyes** through activation and rollback. Start with the single-user interface. Show the change to multi-user navigation before introducing a second person and a sample team for permission checks. Each branch adds its instructions and captures when it delivers the relevant screen.

| Branch | Task chapters | What the pictures should make clear |
| --- | --- | --- |
| 01–03 | Sign in locally, open My pages, change the owner password, sign out, enable optional personal API tokens, create and revoke one | A single library, no team setup, available scopes and the effect of resetting credentials |
| 04–05 | Publish a single HTML file or an asset folder, open the receipt, navigate an interactive page and return from focus | Stable URL, page toolbar, focus and exit controls, blocked-feature warning |
| 06 | Browse from breadcrumbs or sidebar, pin and reveal the tree, search by title, create and rename nested folders, move by drag or menu, trash and restore | Left-edge control, **Field guides** breadcrumb, results, destination, audience change, confirmation and recovered item |
| 07 | Find drafts, compare files, preview, activate or discard, resolve a stale activation, view history, roll back and withdraw | Active and inactive content, affected audience, exact action buttons and the resulting version |
| 08 | Connect an MCP client, save and activate through CLI or HTTP, check status and recover a timed-out request | Where to find connection settings, examples of saved and active results and how to open a version |
| 09 | Find the project switcher after enabling multiple users, create shared projects, manage local groups, invite members, inspect inherited roles, share a single page and add or remove Owners | Direct versus inherited entries, effective access and what the other person sees in **Shared with me** |
| 10 | Create restricted and anonymous links, choose live or snapshot, set expiry, copy and revoke | Audience and version selectors, public-sharing warning, recipient view and revocation result |
| 11 | Sign in with Microsoft, map a group, set membership lifetime or Graph refresh interval and resolve expired access | Show both Graph settings. With Graph off, follow an agent's sign-in link and retry. With Graph on, inspect last sync, failed checks and **Refresh now**. Link tenant setup to the operator guide. |
| 12 | Register public and confidential OAuth clients, connect the CLI and an MCP client, review requested permissions, choose projects and revoke access | Show the client identity, requested actions and consent choice. Verify an authorized submission and a denied request after revocation. |
| 13 | Filter by folder, switch on page text search, interpret excerpts and handle missing results | Difference between filtering the tree and searching the library, text toggle and authorized paths |
| 14 | Create a page, edit a file, replace an image, save privately, resume, preview and activate | Private draft, saved version, unsaved changes, file errors and first activation |
| 15 | Transfer between projects, recover ownership, restore a conflicting name and empty Trash when enabled | Lost access, revoked links, preserved history, approval boundaries and the irreversible confirmation |
| 16 | Set administrator policies and verify a complete workflow as a new user | Show each setting beside its consequences. Check every chapter on the integrated version. |

Write separate short articles for distinct tasks within a row. Include every supported screen, dialog, menu and consequential setting in the coverage inventory. Cover keyboard alternatives and touch-specific layouts. For terminal-only steps, use copyable commands, sanitized output and an explanation of the next action. Link to the corresponding UI result whenever there is one.

## A walkthrough from the guide

### Activate an agent’s update

Sign in as an Editor or Owner. The page is live at v1. The agent has saved v2.

1. From **Drafts → Inactive versions**, select **Through Webb’s eyes**. Check the author and base version.
2. Inspect the changed files. Select **Preview** and test the calculator while readers continue using v1.
3. Check who will see the new version. Select **Activate** and confirm **Activate v2**.
4. Open history. Check the event and compare with v1. Activating v1 again will add an event while preserving both versions.

If the active version changed, reopen the comparison before choosing. If activation is unavailable, check access and any author or withdrawal warning. The [illustrated chapter](../docs/guide/versions.md) shows the controls, the confirmation and the result. Include separate captures of a partial diff, the timeline, a stale action and discarding an inactive version.

## Screenshot and annotation workflow

1. Run the built application and real browser against an isolated, repeatable sample database. Pin the browser, viewport, fonts, locale and sample timestamps. Wait for data, images, menus and focus states to settle. Use a clean browser profile and synthetic names, accounts and URLs.
2. Capture the actual interaction with Playwright using accessible roles and labels. Store the workflow, step number, target locator and caption together in `tests/guide/`. Use stable names such as `docs/guide/images/versions/publish-audience.png`. Keep intermediate captures and traces out of the repository.
3. Locate each target in the rendered screen. Draw a high-contrast circle around a button or icon, an outline or translucent highlight around a row or region, and a short arrow only when the relationship is unclear. Use numbered markers that match the instructions. Render overlays in the test fixture only, with no layout changes or production annotation code.
4. Show enough navigation context to orient the reader. Crop to the relevant panel when a full screen would make the labels too small. Split crowded images into successive steps. Include a second mobile capture when navigation or control placement changes. Capture before and after consequential actions.
5. Make every step understandable without the picture. Use the visible control name in the text and write useful alternative text and captions. Distinguish actions by shape and numbering as well as color. Keep annotations clear of labels, values and adjacent controls.
6. Never capture a live secret, usable share link, cookie, real directory roster or private file. Use inert samples and mask secret fields before capture. Check final pixels and metadata. Commit only reviewed figures alongside their matching guide text.

Provide an explicit `npm run guide:capture` in the web project, filterable by article, plus a read-only `npm run guide:check`. Use the [Dispatch capture approach](reuse.md#agent-dispatch) as a reference. Ordinary verification checks the guide without rewriting committed images.

## Acceptance

- Map all shipped user actions to articles and all visual workflows to annotated figures. Add a coverage check when adding or renaming a control or setting.
- Run the capture scenarios against the release candidate. Fail on a missing, ambiguous, hidden or clipped target. Flag visual differences for human review. Verify placement at normal reading size and enlarged.
- Validate Markdown links, routes, headings, figure references, captions, alt text, keyboard access and bundled assets. Verify a clean repository checkout and a running installation without GitHub access.
- Have a reader follow the guide using only its instructions to publish, find, update, activate, share, revoke and recover a sample page. Verify what a second user can see. Repeat the relevant navigation on a narrow screen. Fix discrepancies before accepting the release.
