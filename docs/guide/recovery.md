# Restore pages, transfer a folder or recover ownership

**Trash** is the place to recover a missing page or folder. If the page still opens and you need an older version, use **Version history** instead. The examples below use a separate folder beside **Through Webb’s eyes** in **My pages → Field guides**.

## Move a page or folder to Trash

You must own the project. In the main list, select the three dots beside the item and choose **Move to Trash**, then **Review changes**. For a folder, this includes its contents.

1. Check the number of versions, drafts, direct grants and links. People lose access while the items are in Trash. Pages revokes the sharing links.
2. Open **View affected items**. Make sure you recognize the pages and folders.
3. Select **Move to Trash** to remove them from the library. Choose **Cancel** if anything looks wrong.

![Move to Trash shows the access count, expanded list of two pages and their folder, and confirmation button.](images/recovery/trash.png)

*Two direct grants and two links are affected (1). The two pages and their folder (2) move together when you confirm (3).*

## Restore a folder when the name is taken

Open **Library → Trash**. On a phone, tap the panel icon at the upper left to open **Library**. With a keyboard, use Tab to reach a control and Enter to select it. Escape closes an open dialog before confirmation.

1. If you see **All owned projects**, select the project under **Trash in**. Single-user installations already show your own library.
2. Check the name, date and item count, then select **Restore**. The folder and everything moved with it count as one batch. Items moved to Trash earlier have their own batches.

![Narrow Trash screen with My pages selected and a Restore button for Observation notes.](images/recovery/find.png)

*On a small screen, the project selector (1) sits above the Restore button (2).*

If another folder already has the same name, Pages asks you to choose a different name. Your existing folder stays untouched.

1. Change **Name after restore**. Here we use **Recovered observations**.
2. Check the folder path. To keep the original location, leave it selected. If the parent is unavailable, select **Use project root**, then open any destination folder in that project.
3. Select **Review changes**. Check who will have access and which [agent activation policy](accounts.md#choose-where-an-agent-can-activate) will apply. Select **Change destination** to revise the location, or **Restore** to continue.

![Restore from Trash with a replacement name, the project root option and Review changes.](images/recovery/rename.png)

*Replace the conflicting name (1), optionally change the location (2), then select Review changes (3) to check the new name.*

Open **Field guides** again. The existing **Observation notes** and the restored **Recovered observations** appear separately. Open a restored page and check its **Version history**.

![Field guides now contains the original new folder and a separate restored folder called Recovered observations.](images/recovery/restored.png)

*The existing folder (1) and the recovered folder (2) both remain available.*

Direct permissions on the restored items take effect again. The destination can also grant access through a parent folder. **Old sharing links stay revoked.** Inspect **Share** before you [create replacement links](sharing.md).

## Transfer a page or folder between projects

In multi-user mode you can transfer an item between two projects you own. To hand over an entire shared project to another person, use [project membership](teams.md#share-ownership) instead.

Open the three dots beside **Recovered observations** and choose **Move to folder**. This works with a keyboard or touch screen without dragging.

1. Choose the **Destination project**. Open a folder there if needed. This example uses the top level of **Lunar Survey**.
2. Select **Review changes**.

![Move to folder with Lunar Survey selected as the destination project and the Review changes button.](images/recovery/destination.png)

*Choose a project (1) and review the proposed transfer (2).*

1. Read the transfer warning. Pages keeps the content and version history, removes direct grants on the transferred items and revokes their sharing links.
2. Check the agent activation policy. A transfer clears overrides on the selected items. They inherit from the destination.
3. Compare **Before** and **After** for inherited access. An Editor in the destination can read eligible source files and history. Check **View affected items** before including the whole folder.
4. Select **Move** if the destination and new audience are correct. To reconsider, select **Change destination** or **Cancel**.

![Transfer warning and inherited roles showing Mira Quinn as an Editor in the new project, with Move highlighted.](images/recovery/transfer.png)

*The warning (1) covers old grants and links. Check the new policy (2) and inherited roles (3) before you move (4).*

Open the new project and find the folder. Check the path, open each page and verify any needed new sharing permissions.

![Lunar Survey in the breadcrumb and the transferred Moonrise page in Recovered observations.](images/recovery/transferred.png)

*The breadcrumb shows Lunar Survey (1). Moonrise (2) still has its active version.*

If the transfer is blocked, resolve private working drafts, activate or discard any inactive versions, finish active uploads or let them expire, and restore any separately trashed descendants. If a confirmation expires or the selection changes, review it again before confirming.

## Empty Trash permanently

**Empty Trash removes every batch in the selected project, including versions and drafts. You cannot undo this in Pages.** Restore anything you need first. The administrator controls this option under **Management menu → Settings → Site settings → Enable Empty Trash**, then **Save site settings**.

1. Sign in again as project Owner. Within five minutes, open **Library → Trash**. In multi-user mode select one project. **Empty Trash** stays hidden for **All owned projects**.
2. Choose **Empty Trash**, then **Review changes**. Read the project name, batch names and counts. Pages with only discarded private drafts appear as a count to protect their authors’ privacy. They have no **Restore** action.
3. Type the exact project name in the confirmation field. Select **Empty Trash** only if the entire list can go.

![Permanent Empty Trash confirmation with the exact project name, list of batches and final Empty Trash button.](images/recovery/empty.png)

*The typed name (1) must match the project. Check every batch (2) before the irreversible confirmation (3).*

![Trash is empty for the selected Lunar Survey project after the permanent removal.](images/recovery/emptied.png)

*Check that the intended project (1) shows Trash is empty (2). Other projects keep their Trash.*

## Recover a disabled owner’s project

In multi-user mode, a disabled account or confirmed directory block can leave a project without an active Owner. If another Owner is available, ask them to [update membership](teams.md#share-ownership). Team members keep their own shared project access. A suspended personal library stays private. If the owner is returning, ask an administrator about restoring the account and resuming the library before requesting a change of ownership.

1. As an administrator, sign in again. Within five minutes, open **Management menu → Settings → Recovery**.
2. Match the project and the short identifier beside each Owner’s name to the approved request. A shared project appears here only when none of its Owners can manage it. Select **Request recovery** for the correct row.

![Settings Recovery lists personal libraries and the Sky archive shared project with two disabled Owners.](images/recovery/recovery.png)

*Open Recovery (1). Verify the owner and whether the selected row (2) is Personal or Shared.*

Both recovery options preserve content and history and revoke existing sharing links. The effect on previous permissions depends on which row you choose.

### Reassign a shared project

In **Reassign project**, verify the project and every previous Owner. Choose the **Proposed new owner**, enter a **Reason** and select **Request recovery**. If the request is approved, the new Owner replaces all previous Owners. Other members retain their grants. The project's agent activation settings stay in place.

![Reassign project dialog for the Sky archive team with a new owner chosen and the reason filled in.](images/recovery/reassign.png)

*Check the project and both Owners (1), explain the handover (2) and request independent review (3).*

### Convert a personal library

**Convert personal project** makes the library a shared project under the new owner and removes all prior grants. Only people can activate versions after conversion. The new Owner can allow agents if site settings permit it. A returning former owner gets a fresh personal library. Only request a conversion with explicit organizational authorization.

1. Search for the **Proposed new owner**, choose the person and verify their name.
2. Enter a clear **Reason**. For a personal conversion, also enter the reference to the explicit **Organizational authorization**. Keep sensitive documents and passwords out of the form.
3. Select **Request recovery**. This creates a request without granting access.

![Personal library conversion form with selected recipient, organizational approval reference and Request recovery button.](images/recovery/convert.png)

*Check the recipient (1), record authorization for the conversion (2) and send the request for review (3).*

### Follow up on either request

Check the proposed handover before closing the dialog. Review the number of pages, folders and activated versions. Check how many memberships, grants and links are affected. If the project, recipient or scope looks wrong, ask the operator to reject the request.

![Pending recovery with the request identifier, expiration, content and access counts and a warning about conversion.](images/recovery/pending.png)

*Copy the request identifier (1), note the deadline (2), review the scope (3) and read the consequence for this project (4). The example identifier is masked.*

Send the identifier through your approved internal channel. An independently authorized operator must inspect and apply or reject the request within 24 hours. The requester, the previous Owners and the proposed new Owner cannot approve it. If the account or project changes, ask the operator to check the request before submitting another. After approval, have the new owner open the project and review its members and sharing settings.
