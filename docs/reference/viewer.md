# Viewing active pages and previewing versions

Open the active version at `/p/{page_id}`. Share this stable address with people who already have permission. Use a [view-only link](sharing.md#view-only-links) to give someone access to just the selected page. A link recipient needs no library role. A frame URL contains a short-lived secret and should never be copied into a message, bookmark, log or analytics event.

To try an **inactive version**, open the `version_url` from the save receipt or choose the version in **Drafts**. The address `/versions/{submission_id}` opens the [version details](../guide/versions.md). Check the files and warnings before choosing **Preview**, which runs the page’s scripts. A first save has no active page to open yet. On an existing page the ordinary page address continues to show the active version until someone activates another one.

## Opening a view

The management origin accepts JSON at the following paths under `/api/v1`. Supply the exact management `Origin` and, whenever a session cookie is present, its `X-CSRF-Token`. The endpoints reject agent credentials and use no operation ID.

| Request | Access required |
| --- | --- |
| `POST /views` with `page_id` | Viewer, Editor or Owner. Selects the active version. |
| `POST /views` with `page_id` and `version_no` | Editor or Owner. Pins an active or previously active version by number. |
| `POST /views` with `submission_id` | Editors and Owners can preview an inactive numbered version. Only the author with current editing access can preview a private working draft. |
| `POST /links/redeem` with `secret` | An active link. A restricted link also requires a signed-in current recipient, including eligible group members. Links for anyone require public links to be enabled. |
| `POST /views/renew` with `ticket` | An unexpired ticket and continuing permission. Session-bound tickets require the same browser session. |

Successful responses include `url`, `ticket`, `expires_at` in UTC, `page_id`, `title` and `version_no`. A ticket created with `submission_id` has a null `version_no` even when previewing a numbered inactive version. Get its `version_no` from `GET /submissions/{submission_id}/version`. Load the URL in a single persistent iframe. Keep controls for activation and sharing in the management UI outside that frame.

Pass the secret from `/s#<secret>` only to the redemption endpoint. Remove it from the address bar promptly. A restricted link without a session returns HTTP 401. During sign-in keep the secret only in temporary tab state, separate from return URLs and identity provider requests.

## Ticket lifetime and version changes

Pages stores the ticket digest and pins one immutable package. The lifetime is up to 15 minutes, capped by session, session idle and link expiry as applicable. Asset reads never extend it. Renew the same ticket from the shell before the deadline to preserve scroll position, form inputs and script state.

When the active version changes, including a rollback, existing page and live-link tickets can finish loading the original files until the ticket expires, for at most 15 minutes. Withdrawal immediately blocks further requests for the withdrawn files. While a different version is active, renewal returns HTTP 409 with `active_version_changed`. Offer to reload the active version. A history view or snapshot link can still renew its chosen version.

Replacing a working draft, discarding it or saving it as a numbered version closes the working preview. Activating or discarding an inactive version closes its preview. Request a new ticket for the new target. A view-only link cannot open a working draft or an inactive version.

Each file request checks the ticket and its authorization again. Expiry, logout of a bound session, removal of the required access, link revocation, Trash, project suspension or package withdrawal can stop further reads. Remove a frame that loses permission. A recipient can save any bytes already delivered, and code already loaded can continue running.

## Content origin

Serve `GET` and `HEAD /v/{ticket}/{path}` on a dedicated HTTPS content host. Keep management cookies host-only. The content listener rejects cookies and authorization headers. Redact the entire asset path at proxies and disable response caching. A ticket is transferable while active and provides access to every file in its selected package. The service never exposes a general blob lookup.

Media players can seek using one byte range per request. A range such as `Range: bytes=0-1` returns HTTP 206, `Content-Range` and the selected bytes. Open-ended and suffix ranges also work. An invalid, out-of-bounds or multipart range returns HTTP 416 with the total length. HEAD returns the same headers without any content. Authorization checks precede all range responses.

Content responses specify the server-selected media type, `nosniff`, `private, no-store` and `no-referrer`. CSP restricts embedding to the management origin and applies `sandbox allow-scripts allow-forms` even on a direct document load. The shell applies the matching iframe sandbox. Scripts run under an opaque origin. Ticketed assets allow credential-free CORS so local JavaScript modules, bundled JSON and fonts work.

Use relative URLs inside a [static package](packages.md). Inline scripts and styles are supported. Fetches, external script files, stylesheets, images, media and fonts are limited to the ticket's URL prefix, with an extra `data:` allowance for images. Handle form events locally with `preventDefault()`. CSP blocks outbound form submissions, workers, objects, embedded frames and base URL changes. Avoid browser storage, downloads, popups, native dialogs and dynamic code compilation.

Review source before opening interactive previews. Sandboxing limits browser privileges. It cannot stop a page from displaying sensitive information or attempting navigation. Exclude secrets from the package and keep the viewer separate from trusted management actions.
