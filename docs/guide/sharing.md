# Share a page, folder or view-only link

**My pages** starts private. As the owner, decide whether people should find an item in the library or open a single page from a link. Publishing alone does not invite anyone.

| What you want | What to choose |
| --- | --- |
| Send someone who already has access straight to an item | **Copy private address** in the three-dot menu. It grants no new permissions. |
| Let a person or group find a page or folder in search and browse it | **Share → Library access** |
| Let teammates browse an entire shared project | **Members** at the project root. See [manage teams](teams.md). |
| Let named people read one page by link | **Share → Links → Restricted link** |
| Let anyone holding a link read one page without signing in | **Share → Links → Anyone with the link** |

Open **Through Webb’s eyes** and select **Share**. On a phone, open **Page actions** (the three dots) and choose **Share**. For a folder, use its three-dot menu. With a keyboard, use Tab to reach the control, Enter to choose it and Escape to dismiss the dialog.

![A published guide with the Share and Page actions buttons marked on the toolbar.](images/sharing/toolbar.png)

*Share (1) and Page actions (2) both lead to the sharing controls.*

The owner manages sharing. Named recipients need a multi-user installation. In single-user mode, **Share** appears on pages only when an administrator allows public links. Folders use library access only.

## Add a page or folder to someone’s library

1. Choose **Library access**. Under **Add a person or group**, search by name and select the intended entry. Check whether it is a person or a group. This example uses the **Sky readers** group.
2. Set the role. **Viewer** can read. **Contributor** can also inspect source and history and submit work. **Manager** can also organize and publish. Folder access applies to its contents, including items added later.
3. Choose **Save access** and look for **Access updated**. If someone else changed the audience, reopen the dialog and check the current entries before trying again.

![Library access dialog granting the Sky readers group Viewer access to the guide.](images/sharing/grant.png)

*In Library access (1), check the recipient and role (2), then Save access (3).*

### Check what the recipient can see

Reopen **Share → Library access**, expand **Why can they see this?** and search for a person. Select their name. The **Effective role** reflects saved permissions from the project, parent folders, item and group memberships. The strongest applicable role wins.

![Mira Chen’s effective role is Viewer through an item grant to Sky readers.](images/sharing/sources.png)

*Expand the access check (1). The result (2) explains why Mira can open the guide.*

Ask a recipient outside the project to open **Library → Shared with me**. They should see the shared page or folder. Private parents and neighboring items stay out of view. Existing project members can find the item inside their project. A recipient can use **Why can I see this?** in the item menu to inspect their own permissions.

![Mira’s Shared with me view lists Through Webb’s eyes without the owner’s private folders.](images/sharing/shared.png)

*Shared with me (1) leads directly to the shared page (2).*

To remove direct access, select the × beside the person or group and choose **Save access**. Check their effective role again. They may still have access through a parent, another group or an independent link. If the restriction needs to apply across the project, review [project membership](teams.md).

## Create a restricted link

Use this when someone should read the published guide without adding it to their library. The example below uses a link after removing the group’s direct grant.

1. Choose **Share → Links**. Under **Who can use the link**, select **Restricted link**. Add each person or group that should be able to open it.
2. Choose **Live · latest published** to follow future publications. For a fixed version, choose **Snapshot · fixed revision** and select a published **Revision**. If access should end automatically, enter a future **Expiry** in local time.
3. Check the recipients and select **Create link**.

![Restricted link for Sky readers set to follow the latest published revision.](images/sharing/restricted.png)

*Check the audience (1) and content (2) before choosing Create link (3).*

Choose **Copy** while **Link created** is open. If clipboard access fails, copy the selected text manually. Choose **Done** after you have saved the address somewhere appropriate. Send it to the intended recipients. If you lose the link, revoke it and create another.

![The one-time link display with its address masked and Copy and Done marked.](images/sharing/copy.png)

*Copy (1) before choosing Done (2). The address is masked in this example. Pages shows it once.*

A recipient opens the original link and signs in with the account you selected, or an account in the chosen group. Forwarding the address to someone else does not give that person access. The link by itself adds nothing to **Shared with me** or search.

![Restricted shared page sign-in asks the recipient to use the intended account.](images/sharing/sign-in.png)

*Open a shared page (1) prompts the recipient to use the right account (2).*

## Share a snapshot with anyone holding the link

An administrator must enable **Management menu → Settings → Publishing → Allow anyone with the link** and choose **Save site settings** first. Public links work in both single-user and multi-user installations.

1. In **Share → Links**, select **Anyone with the link**. Anyone who receives a forwarded copy can open the published files. Check the whole package for sensitive content.
2. Choose **Snapshot · fixed revision** and verify the revision, such as **v1**. A later publication leaves this link on v1. Choose **Live · latest published** only if future updates should also go to this audience.
3. Check **Expiry**. Pages suggests 30 days for this audience. Change it to a future local time or clear it for no scheduled expiry. Select **Create link**, confirm the warning and copy the address before choosing **Done**.

![Anyone with the link selected, with the public warning, v1 snapshot and local expiry marked.](images/sharing/public.png)

*Review the public warning (1), version (2) and expiry (3). Switching audiences resets the suggested content and expiry choices.*

To test a public link, open it in a private browser window while signed out. The guide should open directly. View-only pages can still run their own interactive controls. The link gives no library, editing or history controls. Readers can save files their browser receives.

![The standalone guide opens without a library toolbar and its photo calculator still works.](images/sharing/reader.png)

*The shared content (1) and its calculator (2) work without signing in.*

## Revoke a link or replace a lost one

Open **Share → Links** and scroll to **Existing links**. Check the audience, revision, creation date and expiry. Select **Revoke** on the intended row and confirm. This stops that link for everyone who received it. Repeat for each link you want to close.

![Existing links lists the public snapshot and the restricted live link separately.](images/sharing/existing.png)

*The public snapshot (1) and restricted live link (2) have separate Revoke buttons.*

![The same public and restricted link entries now both display Revoked.](images/sharing/revoked.png)

*Both entries (1 and 2) now say Revoked. Other permissions remain in effect.*

Revocation blocks future opens. It cannot retrieve copies people already saved. Turning off public links revokes existing public links. Moving a page to Trash revokes its links, and [restoring it](recovery.md) leaves those links revoked.

If a link fails, reopen the full address you received. The reader removes the private part from the browser address bar after opening. Check the signed-in account, group membership and expiry. Ask the owner to verify the link and revision are still available before requesting a replacement.
