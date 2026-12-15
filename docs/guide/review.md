# Review a draft and manage revisions

A pending draft leaves the published page unchanged. In this example, an agent proposes changing **Through Webb’s eyes** from 15 to 20 seconds per photo. You can check the calculation before readers see it.

Sign in as a Manager or Owner to publish or reject a proposal. A Contributor can check their own submission. An agent can submit work for review, but only a person can approve a pending draft.

## Find the proposal

Open **Drafts** in the sidebar or use the **Management menu** at the top right. On a phone, tap the menu with three lines. A review address from an agent also opens the proposal after you sign in.

![The phone menu with Drafts just below My pages.](images/review/mobile.png)
*Choose Drafts to see proposals you can review and your own work.*

1. Open **Pending review**. On a team installation, use the project filter to narrow the list.
2. Select **Through Webb’s eyes**. Check the author, summary and revision number. Several people can propose changes to the same version.

![Pending review selected with the proposal to change the exposure to 20 seconds.](images/review/find.png)
*Ada’s proposal starts from v1. A draft for a page with no publication yet says New page.*

## Check the files and try the page

1. Check **Based on v1** under the author’s name. Use **Open current** to read the published version. Return to the proposal from **Drafts**.
2. Under **Changes**, select each changed file. A minus sign (−) marks a line removed from the current file. A plus sign (+) marks a line added to the proposed file. Check added and removed files too. A submission replaces the whole set.
3. Review warnings before choosing **Preview**. Preview runs the submitted scripts in an isolated frame. Only run code you are comfortable reviewing.

![Review details, expanded data.json with the old and proposed values, and Preview.](images/review/compare.png)
*The proposed data changes the exposure from 15 to 20 seconds. The form warning reminds you to test the local calculation.*

If you see **Partial preview** or a notice that the comparison is truncated, select **Read full current file** and **Read full proposed file** to inspect the rest of the text. Added and removed files have just one version to read.

In **Preview**, enter 3 in **Photos** and choose **Calculate**. Check that the result is **60 seconds**. Close the dialog with the × button or Escape. Try any other links, controls or images that matter to your readers.

![Interactive preview with a result of 60 seconds for three photos and the Close dialog button.](images/review/preview.png)
*The preview uses the proposed files while the live calculator still uses 15 seconds per photo.*

## Publish or reject

1. Read **Who will see it**. A live link follows new publications. A snapshot stays on its selected revision. Check the audience with the owner if you have questions about inherited grants.
2. Select **Publish** to open the confirmation. If changes are needed, select **Reject** instead.

![Who will see it identifies a private audience, with Publish beside Reject.](images/review/audience.png)
*Publishing this example keeps the page private. Publication by itself creates no sharing link.*

Confirm the page title and proposed version. Add a publication note if useful, then choose **Publish revision**. The viewer opens the new revision at the same page address. Competing proposals based on the earlier revision close as superseded.

![Publication confirmation for v2 of Through Webb’s eyes and the Publish revision button.](images/review/publish.png)
*Cancel returns to the review. Publish revision makes the proposed package live.*

To decline a proposal, enter a clear **Reason** and choose **Reject draft**. The author can read the decision under **Drafts → Closed**. Readers keep their current version. If you wrote the proposal and want to revise it, use **Edit a copy** before deciding and [request review again](editing.md).

![Rejection dialog with a reason to keep the live calculation and the Reject draft button.](images/review/reject.png)
*Here Ada declines an attempted restore, keeping the 20-second calculation.*

For a rejected first publication, an Owner can open the proposal under **Drafts → Closed** and select **Move to Trash**. This is available only while the page has no publication, pending proposal or working draft.

## When a decision cannot proceed

If another change affects the proposal or its audience, select **Try again**. Reread the refreshed comparison and audience before confirming. If the live revision changed, ask for a new submission against the latest version. If the first title is already taken, use **Rename page** when offered and check the proposal again.

![Review confirmation displaying the warning to check the proposal again after a change.](images/review/stale.png)
*Pages stops publication from an outdated review. Check the refreshed details before proceeding.*

If **Publish** is missing or unavailable, check that the proposal is pending and you have Manager or Owner access. A security block on the author or submitting credential can prevent publication. Ask for a fresh submission from an authorized author. Private working drafts stay with their authors until they request review.

## Compare and restore earlier revisions

Select the version number in the viewer toolbar to open **Revision history**. You need Contributor access or higher. On a keyboard, Tab to the control and press Enter.

1. Find the revision marked **Current**. After the example update, this is **v2**.
2. Beside an earlier revision, choose **Preview** to view it or **Compare** to inspect its differences from the current one. Choose a changed file to open the text comparison. Select **Back to history** when done.

![Revision history showing v2 marked Current above v1 and its Compare control.](images/review/history.png)
*The history keeps the earlier publication and records who submitted and published each revision.*

To bring back an older version as a Manager or Owner, select **Restore** beside it. Check the version and select **Create restore draft**. Review and publish it like any other proposal. Restoring v1 over v2 this way creates v3 and keeps both earlier versions.

![Confirmation to create a restore draft using the files from v1.](images/review/restore.png)
*Creating the restore draft leaves v2 live until someone publishes the restore.*

## Stop access to a sensitive package

An Owner can select **Withdraw** in revision history. Use this when the files must stop being served, even through earlier copies. **Withdrawal is irreversible.**

1. Check all affected revision numbers and the link count. Several revisions can use the same package.
2. Enter a reason without repeating sensitive details. Select **Withdraw package** only after checking the impact. Choose **Cancel** to back out.

![Withdrawal warning listing the affected revision and link count above the final confirmation.](images/review/withdraw.png)
*Withdrawal blocks every listed copy of the package on this page, including its affected snapshot links.*

If the current revision is withdrawn, Pages stops serving the page. A safe replacement requires review and publication. Check other pages for copies separately. Withdrawing a package cannot recall files a reader already saved.
