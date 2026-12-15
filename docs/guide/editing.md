# Edit a page and request review

You can start with a blank page, edit a published page or import files. You need Contributor access or higher. **Save draft** keeps work private. **Request review** lets a reviewer see the saved files. Readers see the changes only after publication.

## Open the editor

For an existing page, open **Page actions** using the three dots in the viewer toolbar and choose **Edit source**. On a phone, tap the same menu. The file list appears above the editor on small screens.

![Page actions on a phone with Edit source selected beneath Open page.](images/editing/mobile.png)
*Edit source starts from the current publication and keeps its other files.*

For a new page, open a destination such as **My pages → Field guides** and select **New page**. Try creating a short packing list for an evening under the stars.

1. Enter **Dark-sky checklist** in **Page title**. This names the library entry.
2. Select `index.html` in **Files**. Change the heading and add checklist items. The HTML controls what readers see inside the page.
3. Fill in **Change summary** to help a reviewer understand your work.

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

Use **Find text** and **Find next** to locate a passage in the selected file. **Undo** and **Redo** apply to edits in that text field. Save before switching tasks.

## Add or replace files

The controls beside **Files** let you create a **New file**, **Add files** from your device or **Import folder**. Importing keeps the relative paths inside the chosen folder. Check the replacement list before accepting. Keep a root `index.html` and use relative references like `./sky.svg`. Include your scripts, styles, images and data in the page.

1. To update an image, choose its name in **Files**.
2. Select **Replace file** above the selected file. Pick the replacement on your device and confirm. Keep the same file format. The original path stays in place, so existing references still work.

![The selected sky.svg file in the file list and Replace file above the editor.](images/editing/replace.png)
*SVG opens as text. Replace file lets you choose a new image without rewriting that text.*

**Rename file** changes the path. Update any references to the old name. **Remove file** asks for confirmation and removes the file from the working copy. You cannot rename or remove `index.html`. Check the entire list before review because each publication replaces the complete set of files.

If **New file** reports that a path already exists, enter a different name or cancel and select the existing file. Use simple relative paths such as `scripts/list.js`. Each file can be up to 10 MiB. A page can have up to 256 files totaling 25 MiB. Leave out private notes, credentials and any data readers should never receive.

![New text file dialog showing that sky.svg already exists at the chosen path.](images/editing/duplicate.png)
*Choose a unique path for a new file. Use Replace file to update an existing path.*

## Save, resume and preview

Select **Save draft** or press Ctrl+S on Windows or Linux, or Command+S on Mac, with focus in the editor. Wait for **Private draft saved**. If saving fails, keep the editor open and correct the reported file or access problem before trying again.

![Private draft saved status above the file list and Preview in the editor toolbar.](images/editing/saved.png)
*The private copy belongs to you. Preview saves any outstanding edits before opening it.*

To return later, open **Drafts** from the library or the **Management menu**. Choose **My working drafts** and select the page marked **Continue draft**. To stop work permanently, open the draft and choose **Discard draft**. Confirm only if you are ready to lose that working copy and any unsaved edits.

![My working drafts with the Dark-sky checklist entry marked Continue draft.](images/editing/resume.png)
*The author can resume saved work before anyone else reviews it.*

Choose **Preview** to try the saved page. Check the image and tick **Red headlamp**. Close the preview with × or Escape. The preview runs local scripts in isolation. If a file is missing, check its exact name, capitalization and relative path. Bundle remote dependencies locally. Interactions inside the preview do not change the saved source.

![Private preview displaying the star field and a checked Red headlamp box.](images/editing/preview.png)
*Use the preview to check the page as a reader would before asking for review.*

## Submit the saved copy

Select **Request review**. If you have another pending proposal based on the same revision, choose whether to keep it or replace it under **Previous proposal**. Check your saved package and change summary, then choose **Submit for review**.

![Review request explaining who sees the saved package and showing Submit for review.](images/editing/request.png)
*Submitting moves this copy from private work to Pending review. The live page stays unchanged.*

The review screen opens with **pending** beside the title. You can [review and publish](review.md) if you have permission. Otherwise, a Manager or Owner can open the proposal from **Drafts**. To make another change, use **Edit a copy** on your pending proposal and submit the new copy for review.

If **The live version changed** appears, check what the latest version added or changed. Starting a fresh draft from your files carries over your whole set. Any newer files missing from your copy would disappear when published. Preserve changes you need before continuing and check the new draft in Preview.
