# Set up a team and a shared project

A **group** is a list of people. A **project** contains folders and pages. Here Ada creates a group called **Night observers** and gives its members permission to submit drafts in **Night sky**. Ravi joins through the group. Ada's personal **Field guides** folder stays private.

Your operator must first enable multiple users. A site administrator can create users, groups and projects. A project owner controls its membership. If you only see **My pages**, open **Library** and check for the project selector. Ask the administrator to confirm that your account has access.

## Create a local account

Open the **Management menu** in the upper-right corner, then **Settings → Users → New local user**. If Ravi uses a work account instead, [invite him through Microsoft Entra](microsoft.md).

1. Enter **Ravi Shah** as the **Display name**. People search for this name.
2. Enter **ravi** as the **Username**. Use lowercase letters or digits, with dots, dashes or underscores after the first character. You can edit the display name later. The username stays fixed.
3. Set a unique **Password** of at least 12 characters. Give Ravi the sign-in details through a secure channel.
4. Leave **Site administrator** off. Select **Create user** and check that Ravi appears under **Users**.

![Create local user dialog with the display name, username, empty password field and administrator option marked.](images/teams/user.png)
*Ravi gets a personal library. A separate role gives him access to team content.*

## Put people in a group

Go to **Settings → Groups → New local group**.

1. Set **Group name** to **Night observers**.
2. In **Add a member**, search for Ravi and select the matching account. Check his name below the search box. You can add more people here. Local groups contain individual users.
3. Select **Create group** and check its member count in the list.

![Night observers group with Ravi Shah selected under the member search field and Create group highlighted.](images/teams/group.png)
*The same group can have different roles in different projects.*

## Create the project

Open **Settings → Projects**.

1. Enter **Night sky** under **Project name**.
2. Search for **Ada** under **Project owner** and select her account. Check the name beside **Owner**.
3. Choose **Create project**. Ada now sees **Night sky** under **Your shared projects**. If you chose someone else as owner, ask that person to set access.

![Shared project form showing Night sky as the project name and Ada selected as its owner.](images/teams/project.png)
*The owner is one person. Creating a project leaves its initial library empty.*

## Give the group a role

As the owner, select **Manage** beside the project. You can also open its root in **Library** and choose **Members**.

1. In **Add a person or group**, search for and select **Night observers**.
2. Choose **Contributor** for the group. Check that the result says **group**.
3. Choose **Save access**. Members now have that role across the project.

![Project Members dialog showing the Night observers group with Contributor selected and the Save access button.](images/teams/members.png)
*Adding a person directly also works. Access through other groups continues to apply.*

| Role | What it allows |
| --- | --- |
| Viewer | Browse and read published pages. |
| Contributor | Also read published source and history, create drafts and submit work. |
| Manager | Also review and publish work, create folders and organize content within the same audience. |
| Owner | Also control access and links, trash and restore content, and transfer shared ownership. |

If someone needs just one folder or page, [share that item](sharing.md). Project roles apply throughout the project. A narrower direct role on a page cannot reduce inherited access.

## Switch projects and check what Ravi sees

1. Open **Library** and use the selector above **Filter titles** to switch between **My pages** and **Night sky**.
2. As owner, choose **Members** at the project root to check or change the list.
3. Use **Shared with me** to find individual pages and folders shared with you outside your regular project list.

![Owner view of Night sky showing the project selector, Members button and Shared with me navigation.](images/teams/switch.png)
*The heading confirms which project will receive a new page or folder.*

Ask Ravi to open **Library** in his own session. He can select **Night sky** (1) and check his **contributor** role below the listing (2). He can start a **New page** and submit it for review. The owner manages membership.

![Ravi's separate session with Night sky selected and contributor shown beneath the empty library.](images/teams/contributor.png)
*The group membership gives Ravi contributor access even without a direct entry for him.*

On a phone, tap the panel icon at the upper left. Use the project selector (1) or **Shared with me** (2) and close the panel to return to the page. With a keyboard, use Tab to reach the selector, arrow keys to choose a project and Escape to close an open dialog.

![Mobile Library drawer with project selector above the folder tree and Shared with me near the bottom.](images/teams/mobile.png)
*On a narrow screen the library opens over the current view.*

## Change the group or disable an account

Open **Settings → Groups → Members** beside **Night observers**. Select the remove icon beside Ravi.

1. Check the names being added or removed and the number of projects that could be affected.
2. Choose **Save changes** and confirm to apply the change. To keep Ravi in the group, close the dialog instead.

![Group membership change preview identifying Ravi Shah for removal and the number of affected projects.](images/teams/impact.png)
*Removing Ravi affects every grant to this group. His independent roles still apply.*

Use **Edit** beside a local group to rename it or select **Disable group**. For a Microsoft group, manage membership in Entra. To understand an unexpected permission, open the item's **Library access** and use **Why can they see this?** to inspect the person's current access.

Under **Settings → Users**, choose **Edit** beside a person to update their display name, reset an eligible local password or **Disable account**. A password reset or disable ends existing sessions and revokes agent credentials. Disabling an account also suspends its personal project and revokes its links. Re-enable the account and explicitly **Restore personal project access** after checking that sharing should resume. Create new links if needed.

Use **Account and tokens** to change your own password. An operator handles password recovery for current and former local administrators. Keep at least one enabled local administrator. If a record changed while you were editing it, reopen the list and review the latest version before saving again.

## Review project activity

As the project owner, choose **Members** and expand **Project activity**. Open a recent change to see who made it and which people, groups or roles changed. In **Night sky**, the group gained the contributor role. Use **Refresh activity** to check for newer changes. To verify a person's access today, use the [access check](sharing.md) on a page or folder.

![Recent project activity expanded to show the Night observers group gaining contributor access.](images/teams/activity.png)
*Under Project activity (1), expand the membership change (2) to see who gained access.*

## Rename a project or transfer ownership

Only the owner can do this. Open the shared project's **Members → Project settings**.

1. Check **Project name**. To rename the project, edit this field and select **Rename project**.
2. To transfer control, search **New owner** using at least two characters of the person's display name. Select the intended person.
3. Choose **Review transfer**. If your last sign-in was more than five minutes ago, sign in again and reopen the project.

![Project settings dialog with the project name, new owner search and Review transfer action outlined.](images/teams/ownership.png)
*Check the project name (1), choose the new owner (2) and review the transfer (3).*

Verify the recipient and project. Review pages, folders, history, drafts, Trash, grants and links. The new owner can change access and restore items. Existing links and grants stay in place. Check what access you will keep. Choose **Back** if you need to change anything. If the review expires or the project changes, review it again before confirming.

![Ownership transfer review showing the project contents, warning that Ada will lose access, and Transfer to Ravi Shah button.](images/teams/transfer.png)
*After checking the project (1) and the warning about your own access (2), choose Transfer to Ravi Shah (3).*

After **Ownership transferred** appears, Ravi sees the owner role and can manage members. In this example Ada needs a separate grant to keep working in Night sky.

A personal library stays with its owner. If the current owner is unavailable, ask an administrator about [ownership recovery](recovery.md).
