# Edit a page and save a draft

You can start with a blank page, edit an active page or import files. You need Editor or Owner access. Your working draft stays private. Other editors can inspect a numbered version once you save it. Readers see a version only after activation.

## Open the editor

For an existing page, open **Page actions** using the three dots in the viewer toolbar and choose **Edit source**. On a phone, tap the same menu. The file list appears above the editor on small screens.

![Page actions on a phone with Edit source selected beneath Open page.](images/editing/mobile.png)
*Edit source starts from the active version and keeps its other files.*

For a new page, open a destination such as **My pages → Field guides** and select **New page**. Try creating a short packing list for an evening under the stars.

1. Enter **Dark-sky checklist** in **Page title**. This names the library entry.
2. Select `index.html` in **Files**. Change the heading and add checklist items. The HTML controls what readers see inside the page.
3. Fill in **Change summary** to help other editors understand what changed.

![A new page with its library title, HTML source and change summary marked in the editor.](images/editing/source.png)
*The status reads Unsaved changes while you work. The checklist starts in index.html.*

For a quick test, replace the sample heading with this HTML. The checkboxes work without JavaScript. Add the image line only when you have a matching file.

```html
<h1>Dark-sky checklist</h1>
<img src="./sky.svg" alt="Stars over a mountain ridge">
<p>Before you leave, pack these essentials.</p>
<label><input type="checkbox"> Red headlamp</label><br>
<label><input type="checkbox"> Warm layers</label><br>
<label><input type="checkbox"> Spare batteries</label>
```

In **Find text**, enter part of a line and press Enter or choose **Find next**. Each search moves to the next match in the selected file and wraps to the beginning. Capitalization can differ. To reverse an edit, use **Undo** or Ctrl+Z (Command+Z on Mac). **Redo** or Ctrl+Shift+Z (Command+Shift+Z on Mac) brings it back. Each file has a limited edit history in the current tab. Save before leaving the editor.

## Add or replace files

The controls beside **Files** let you create a **New file**, **Add files** from your device or **Import folder**. Importing keeps the relative paths inside the chosen folder. Check the replacement list before accepting. Keep a root `index.html` and use relative references like `./sky.svg`. Include your scripts, styles, images and data in the page.

1. To update an image, choose its name in **Files**.
2. Select **Replace file** above the selected file. Pick the replacement on your device and confirm. Keep the same file format. The original path stays in place, so existing references still work.

![The selected sky.svg file in the file list and Replace file above the editor.](images/editing/replace.png)
*SVG opens as text. Replace file lets you choose a new image without rewriting that text.*

**Rename file** changes the path. Update any references to the old name. **Remove file** asks for confirmation and removes the file from the working copy. You cannot rename or remove `index.html`. Check the entire list before saving a version. Each version contains the complete set of files.

If **New file** reports that a path already exists, enter a different name or cancel and select the existing file. Use simple relative paths such as `scripts/list.js`. Each file can be up to 10 MiB. A page can have up to 256 files totaling 25 MiB. Leave out private notes, credentials and any data readers should never receive.

![New text file dialog showing that sky.svg already exists at the chosen path.](images/editing/duplicate.png)
*Choose a unique path for a new file. Use Replace file to update an existing path.*

## Save, resume and preview

Select **Save draft** or press Ctrl+S on Windows or Linux, or Command+S on Mac, with focus in the editor. Wait for **Private draft saved**. If saving fails, keep the editor open and correct the reported file or access problem before trying again.

![Private draft saved status above the file list and Preview in the editor toolbar.](images/editing/saved.png)
*The private copy belongs to you. Preview saves any outstanding edits before opening it.*

To return later, open **Drafts** from the library or the **Management menu**. Choose **My drafts** and select the page marked **Continue draft**. To stop work permanently, open the draft and choose **Discard draft**. Confirm only if you are ready to lose that working copy and any unsaved edits.

If this was the last draft of a page that never had a numbered version, Pages moves it to Trash. Owners see only a count. Discarded drafts cannot be restored. An Owner can [empty the project’s Trash](recovery.md#empty-trash-permanently) to free the space.

If a draft says **Withdrawn**, an Owner withdrew a version with identical files. You can still choose **Discard draft** in **My drafts** to close it.

![My drafts with the Dark-sky checklist entry marked Continue draft.](images/editing/resume.png)
*Only you can reopen this working draft.*

Choose **Preview** to try the saved page. Check the image and tick **Red headlamp**. Close the preview with × or Escape. The preview runs local scripts in isolation. If a file is missing, check its exact name, capitalization and relative path. Bundle remote dependencies locally. Interactions inside the preview do not change the saved source.

![Private preview displaying the star field and a checked Red headlamp box.](images/editing/preview.png)
*Use the preview to check the page as a reader would before saving a version.*

## Save a version

Use **Save version** when you want to check the full changes or give another editor a link. This turns the private draft into an inactive, numbered version. Its files are fixed. Open **Drafts → Inactive versions** to find it again. To change its contents, choose **Edit a copy** and save another version.

Use **Save and activate** when this copy is ready for readers. Check the confirmation, then select **Save and activate** again. The page opens at its regular address. A new page now appears in the library for people who have access.

![Dark-sky checklist editor with the Save version and Save and activate controls.](images/editing/save.png)
*Save version (1) leaves the current page alone. Save and activate (2) changes what readers see after you confirm.*

You can also [preview and activate an inactive version](versions.md) later. A different editor activating a version leaves your saved versions intact.

## When the active version changes

If **The active version changed** appears, someone changed what readers see while you worked. Your working copy still belongs to you. Resolve each difference before saving.

1. Compare **Base v1** (where you started), **Mine** (your copy) and **Active v2** (what readers see now). Use **Read full** to see a text file. The version numbers depend on your page.
2. Choose **Keep mine** or **Keep active** for each difference. This selects a whole file. Choosing a side marked **Absent** removes that file. To combine edits in the same file, use **Back to editor**, incorporate the changes you want and save again.
3. Choose **Save fresh draft**. This replaces your previous working copy with a private draft based on the active version. Check the result in **Preview** before saving a version.

![Dialog comparing three versions of index.html, with Keep mine selected and Save fresh draft available.](images/editing/resolve.png)
*Here the new checklist keeps your wording and the identical sky image. Readers continue to see v2.*
