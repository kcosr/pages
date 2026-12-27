# Preview, compare and activate versions

In this example an agent updates the exposure calculator in **Night photography** from 15 to 20 seconds per photo. The agent saves v2. Readers keep using v1 while you try the new calculation. As an Editor or Owner, you can decide when to switch versions.

| What you see | Who can use it |
| --- | --- |
| Working draft | Only the person editing it. [Resume a private draft](editing.md) to keep working. |
| Inactive | Editors and Owners can inspect this numbered version. It has never been active. |
| Active | Readers with access can open this version at the page address. |
| Previously active | Editors can restore this version by activating it again. Snapshot links can still open it. |

A saved version keeps its number and files. **Edit a copy** starts a separate working copy. Each new save as a version gets its own number. Activating a different version leaves the others available in history.

## Find an inactive version

Open **Drafts** in the sidebar or use the **Management menu** at the top right. On a phone, tap the menu with three lines. You can also open the version link from an agent’s receipt and sign in.

![Phone menu with Drafts just below My pages.](images/versions/mobile.png)
*Choose Drafts (1) to find versions waiting for their first activation or your own private work.*

Choose **Inactive versions**. On a team installation, filter by project if necessary. Open **Night photography**. Several versions can be waiting at once. A new page appears in the library only after its first activation. On an existing page, choose **Inactive** in the toolbar to jump to an inactive version.

![Inactive versions selected with the Night photography update to 20 seconds per photo.](images/versions/find.png)
*Choose the Inactive versions tab (1), then check the page, version number and summary (2).*

![The active v1 calculator and an Inactive shortcut in the page toolbar.](images/versions/reader.png)
*The calculator still gives 45 seconds for three photos (1). Editors can open Inactive (2) to try a saved change.*

## Check the files and try the page

1. Check the author, the app or person that made the change and the base version. **Based on v1** describes where the work started. **Active v1** tells you what readers see now. Choose **Open current** to read it.
2. Under **Compare with active v1**, expand each changed file. A minus sign (−) marks a line removed from the active file. A plus sign (+) marks a line added to the selected version. Check added and removed files too. For a new page, check **Source files**.
3. Read the warnings before choosing **Preview**. Preview runs the version’s scripts in an isolated frame. Only run code you are comfortable trying.

![Version details with data.json expanded to compare the exposure values in the two versions.](images/versions/compare.png)
*Check the base and active versions (1), inspect data.json (2) and preview the change (3).*

For a **Partial preview** or a truncated comparison, choose **Read full active file** and **Read full version file** to inspect the rest of the text. Added and removed files have only one side to read.

![A long observing log marked Partial preview with controls for the two complete source files.](images/versions/partial.png)
*Look for Partial preview (1), then read the active file (2) and the selected version’s file (3).*

In **Preview**, enter 3 in **Photos** and select **Calculate**. Check that the result is **60 seconds**. Close the dialog with × or Escape. Try any links, controls and images that matter to your readers.

![Interactive version preview with a result of 60 seconds for three photos and the Close dialog control.](images/versions/preview.png)
*Check the result (1) and close the preview (2). Readers still get 45 seconds from v1.*

## Activate a version

Read **Who will see this version**. A live link follows the active version, including a rollback. A snapshot stays on the selected version. If you have questions about inherited access, [check sharing](sharing.md) before changing the page.

![Private audience summary with the Activate button beside the version actions.](images/versions/audience.png)
*Check the audience (1), then select Activate (2) to open the confirmation.*

Verify the title, version number and audience again. Choose **Activate v2**. The viewer opens v2 at the same page address. A first activation makes a new page visible to people with access. Activation by itself creates no sharing link.

![Activation dialog explaining that readers will see v2 in place of v1.](images/versions/activate.png)
*Check which version will change (1), then confirm the exact version (2).*

Agents always save an inactive version. By default a person activates it. An Owner can [allow a separate agent activation](publishing.md#let-an-agent-activate-a-version) for a new version saved by that same connection.

## Compare any two available versions

In the viewer, select the clock and version number to open **Version history**. On a keyboard, Tab to the control and press Enter. You can also open history from a version’s details.

![Version history with v2 marked Active above v1, its Compare button and the control to activate v1.](images/versions/history.png)
*Find the active version (1). Compare another version (2) before deciding whether to activate it (3).*

Choose **Compare**. Set **From version** to v1 and **To version** to v2. Open the changed file. Choose **Back to history** when done. **Details** shows a version’s author and summary. **Preview** opens its files without changing the active page.

![Comparison between versions one and two with the changed data.json file expanded.](images/versions/pair.png)
*Check the starting version (1), ending version (2) and changed lines (3), then return to history (4).*

## Roll back to a previous version

To bring back the original calculator, choose **Activate** beside v1. Check the entire version, then choose **Activate v1**. Readers and live links now see v1. The page still has two versions.

![Rollback confirmation with the change from v2 to v1 and the Activate v1 button.](images/versions/rollback.png)
*Verify the change to the earlier files (1) and activate v1 (2). You can switch to v2 again later.*

Open **Version history → Activation timeline** to see who made each switch and when. An activation number counts switches. A version number identifies the files.

![The activation timeline shows three changes, from v1 to v2 and back to v1.](images/versions/timeline.png)
*Choose Activation timeline (1). The newest activation (2) uses the same v1 files as the first activation (3).*

## When something changes during activation

If someone switches versions while your confirmation is open, choose **Try again**. Compare against the active version again. Even when the current number looks familiar, someone may have switched away and back. A saved version replaces the entire page. To combine changes, use **Edit a copy** and check every file before saving a new version.

![Activation warning with a retry control after the active version changed.](images/versions/stale.png)
*Refresh the details (1) before deciding whether this version should replace what readers see now.*

If a title is taken before the first activation, enter a **New page title**, choose **Rename page** and check the details again. If you cannot activate, verify your Editor or Owner access. A security incident affecting the author or credential can block first activation. Ask for a fresh version from a trusted author.

## Discard an unused version

If you saved a version that has never been active, or you own the project, open the inactive version and select **Discard version**. Check the number and confirm. The discarded files become unavailable. Readers keep the active version. Each save keeps an independent version. Other inactive versions stay in **Drafts** until you activate or discard them. Even discarded files count toward the project’s 2 GiB limit until the entire page is permanently removed.

![Discarding an unused version leaves the other versions and the active calculator in place.](images/versions/discard.png)
*Check the effect (1) before confirming Discard version (2).*

For a page that has never been active, an Owner can choose **Move to Trash** on its version details. If every version was discarded, look under **Drafts → Discarded**. Previously active versions stay in history.

## Stop access to a sensitive package

An Owner can select **Withdraw** beside an activated version in history. Use this when the files must stop being served, even through earlier copies. **Withdrawal is irreversible.**

1. Check the affected numbers, the link count and whether readers will lose the active page. The list includes inactive versions with identical files. Matching private drafts also become unavailable. Their authors can discard them in **My drafts**.
2. Enter a reason without repeating sensitive details. Select **Withdraw package** only after checking the impact. Choose **Cancel** to back out.

![Withdrawal warning listing the affected version and link count above the final confirmation.](images/versions/withdraw.png)
*Check every affected version and link (1) before withdrawing the package (2).*

If the active version is withdrawn, Pages stops serving the page. Activate a safe version or prepare a replacement. Check other pages for copies separately. Withdrawal cannot recall files a reader already saved.

If the affected versions change before you confirm, cancel and open **Withdraw** again to check the new list.
