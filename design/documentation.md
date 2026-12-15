# README and illustrated user guide

[Product design](../DESIGN.md) · [Implementation plan](../PLAN.md)

The guide is part of the finished application. Someone opening Pages for the first time should be able to find a task, see exactly where to click, follow it to a visible result and recover if their screen looks different. Capture the implemented application with realistic sample data. The current mockups establish the visual direction only.

## What belongs where

| Location | What readers should find |
| --- | --- |
| `README.md` | A short introduction, one representative product image, key capabilities, prerequisites, one verified quick start, and clear links for users, administrators and developers |
| `docs/guide/` | Illustrated walkthroughs grouped by task, from opening the first page to reviewing, sharing, managing access and recovering work |
| `docs/operators/` | Single-user setup, owner password recovery, enabling multiple users, PostgreSQL, origin and TLS setup, Entra registration, OAuth client registration and revocation, operation, backup, restore, incident response and upgrades |
| `docs/reference/` | Supported package features and limits, CLI examples, HTTP and MCP contracts, configuration, roles, error codes and troubleshooting |
| `DESIGN.md` and `design/` | Requirements, implementation choices, database model, security boundaries and tradeoffs |
| `PLAN.md` | Implementation sequence, review checkpoints and acceptance criteria |

Keep the root README useful on a first visit. Lead with the problem Pages solves and what happens when someone publishes. Give an existing user an immediate link to **Open your first page** and an installer a short path to a working instance. Show one small publish example with the expected outcome. Link deeper for full platform setup, policy combinations and internals. Replace the current planning status and local demo directions with tested product instructions as the application becomes available.

## How people reach the guide

Write the guide once in Markdown with relative links and versioned, annotated images. Render it on GitHub and bundle the same material with the application. Put **Help** in the management menu and add contextual links near complicated decisions such as sharing and moving a folder. Keep the viewer toolbar compact. A help visit should preserve the current page, scroll position and unsaved editor work.

Offer a task index, searchable titles and keywords, stable links to articles, related tasks and a keyboard-accessible enlarged image view. Use trusted bundled material. Keep help separate from published user packages, library search and sharing permissions. A recipient of an unlisted page should see no new management controls. Reading help must work without access to the private GitHub repository.

## Walkthrough coverage

Use one consistent sample library across chapters. Follow **My pages → Field guides → Through Webb’s eyes** through publication and revision. Start with the single-user interface. Show the change to multi-user navigation before introducing a second person and a sample team for permission checks. Each branch adds its instructions and captures when it delivers the relevant screen.

| Branch | Task chapters | What the pictures should make clear |
| --- | --- | --- |
| 01–03 | Sign in locally, open My pages, change the owner password, sign out, enable optional personal API tokens, create and revoke one | A single library, no team setup, available scopes and the effect of resetting credentials |
| 04–05 | Publish a single HTML file or an asset folder, open the receipt, navigate an interactive page and return from focus | Stable URL, page toolbar, focus and exit controls, blocked-feature warning |
| 06 | Browse from breadcrumbs or sidebar, pin and reveal the tree, search by title, create and rename nested folders, move by drag or menu, trash and restore | Left-edge control, **Field guides** breadcrumb, results, destination, audience change, confirmation and recovered item |
| 07 | Find drafts, compare files, preview, publish or reject, resolve a stale review, view history, restore and withdraw | Current versus proposed content, affected audience, exact action buttons and the resulting revision |
| 08 | Connect an MCP client, publish through CLI or HTTP, check status and recover a timed-out request | Where to find connection settings, safe examples of published and pending results, and how to open review |
| 09 | Find the project switcher after enabling multiple users, create shared projects, manage local groups, invite members, inspect inherited roles, share a single page and transfer ownership | Direct versus inherited entries, effective access and what the other person sees in **Shared with me** |
| 10 | Create restricted and anonymous links, choose live or snapshot, set expiry, copy and revoke | Audience and revision selectors, public-sharing warning, recipient view and revocation result |
| 11 | Sign in with Microsoft, map a group, set membership lifetime or Graph refresh interval and resolve expired access | Show both Graph settings. With Graph off, follow an agent's sign-in link and retry. With Graph on, inspect last sync, failed checks and **Refresh now**. Link tenant setup to the operator guide. |
| 12 | Register public and confidential OAuth clients, connect the CLI and an MCP client, review requested permissions, choose projects and revoke access | Show the client identity, requested actions and consent choice. Verify an authorized submission and a denied request after revocation. |
| 13 | Filter by folder, switch on page text search, interpret excerpts and handle missing results | Difference between filtering the tree and searching the library, text toggle and authorized paths |
| 14 | Create a page, edit a file, replace an image, save privately, resume, preview and request review | Working draft versus submitted proposal, unsaved changes, file errors and the review transition |
| 15 | Transfer between projects, recover ownership, restore a conflicting name and empty Trash when enabled | Lost access, revoked links, preserved history, approval boundaries and the irreversible confirmation |
| 16 | Set administrator policies and verify a complete workflow as a new user | Show each setting beside its consequences. Check every chapter on the integrated version. |

Write separate short articles for distinct tasks within a row. Include every supported screen, dialog, menu and consequential setting in the coverage inventory. Cover keyboard alternatives and touch-specific layouts. For terminal-only steps, use copyable commands, sanitized output and an explanation of the next action. Link to the corresponding UI result whenever there is one.

## A walkthrough from the guide

### Publish an agent's update

**Before you start** — Sign in as a Manager or Owner. The page is live at v1. The agent has sent an update for review.

1. Open **Drafts** and select **Through Webb’s eyes**. Check the author and base revision.
2. Open **Changes**. Review the modified files and select **Preview** to try the interactive page.
3. Return to the review screen. Check who receives the new version, including anyone using a live link.
4. Select **Publish**. Open the page and verify that history shows v2 as current.

If the current version changed during review, compare the draft with the newer publication. Ask for an updated submission before publishing. If **Publish** is unavailable, check your role and whether the author has submitted the draft for review.

**Planned figures for this article**

| Figure | Screenshot and annotations |
| --- | --- |
| Find the update | Circle **Drafts** and number it 1. Outline the matching row and put 2 beside the title. |
| Check the proposal | Highlight the base revision, changed file and **Preview** button. Match each numbered marker to the accompanying text. |
| Publish safely | Outline the audience summary and circle **Publish**. Keep the adjacent **Reject** label unobscured. |
| Confirm the result | Highlight v2 and its current indicator in history. Show where v1 remains available. |

Use the delivered control labels and final screenshots when publishing the article. The example above specifies the walkthrough and its capture points while the application is in design.

## Screenshot and annotation workflow

1. Run the built application and real browser against an isolated, repeatable sample database. Pin the browser, viewport, fonts, locale and sample timestamps. Wait for data, images, menus and focus states to settle. Use a clean browser profile and synthetic names, accounts and URLs.
2. Capture the actual interaction with Playwright using accessible roles and labels. Store the workflow, step number, target locator and caption together in `tests/guide/`. Use stable names such as `docs/guide/images/review/publish-audience.png`. Keep intermediate captures and traces out of the repository.
3. Locate each target in the rendered screen. Draw a high-contrast circle around a button or icon, an outline or translucent highlight around a row or region, and a short arrow only when the relationship is unclear. Use numbered markers that match the instructions. Render overlays in the test fixture only, with no layout changes or production annotation code.
4. Show enough navigation context to orient the reader. Crop to the relevant panel when a full screen would make the labels too small. Split crowded images into successive steps. Include a second mobile capture when navigation or control placement changes. Capture before and after consequential actions.
5. Make every step understandable without the picture. Use the visible control name in the text and write useful alternative text and captions. Distinguish actions by shape and numbering as well as color. Keep annotations clear of labels, values and adjacent controls.
6. Never capture a live secret, usable share link, cookie, real directory roster or private file. Use inert samples and mask secret fields before capture. Check final pixels and metadata. Commit only reviewed figures alongside their matching guide text.

Provide an explicit `npm run guide:capture` in the web project, filterable by article, plus a read-only `npm run guide:check`. Use the [Dispatch capture approach](reuse.md#agent-dispatch) as a reference. Ordinary verification checks the guide without rewriting committed images.

## Acceptance

- Map all shipped user actions to articles and all visual workflows to annotated figures. Add a coverage check when adding or renaming a control or setting.
- Run the capture scenarios against the release candidate. Fail on a missing, ambiguous, hidden or clipped target. Flag visual differences for human review. Verify placement at normal reading size and enlarged.
- Validate Markdown links, routes, headings, figure references, captions, alt text, keyboard access and bundled assets. Verify a clean repository checkout and a running installation without GitHub access.
- Have a reader follow the guide using only its instructions to publish, find, update, review, share, revoke and recover a sample page. Verify what a second user can see. Repeat the relevant navigation on a narrow screen. Fix discrepancies before accepting the release.
