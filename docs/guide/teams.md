# Set up a team and a shared project

A **group** is a list of people. A **project** contains folders and pages. Here Ada creates a group called **Night observers** and gives its members Editor access in **Night sky**. Ravi joins through the group. Ada's personal **Field guides** folder stays private.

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
*Ada is the first Owner. She can add others once the project exists.*

## Give the group a role

As the owner, select **Manage** beside the project. You can also open its root in **Library** and choose **Members**.

1. In **Add a person or group**, search for and select **Night observers**.
2. Choose **Editor** for the group. Check that the result says **group**.
3. Choose **Save access**. Members now have that role across the project.

![Project Members dialog showing the Night observers group with Editor selected and the Save access button.](images/teams/members.png)
*Adding a person directly also works. Access through other groups continues to apply.*

| Role | What it allows |
| --- | --- |
| Viewer | Browse and read active pages. |
| Editor | Also read source and history, edit, save and activate versions, create folders and organize content within the same audience. |
| Owner | Also control membership, sharing, agent activation and Trash. Only individual accounts can be Owners. |

If someone needs just one folder or page, [share that item](sharing.md). Project roles apply throughout the project. A narrower direct role on a page cannot reduce inherited access.

## Switch projects and check what Ravi sees

1. Open **Library** and use the selector above **Filter titles** to switch between **My pages** and **Night sky**.
2. As owner, choose **Members** at the project root to check or change the list.
3. Use **Shared with me** to find individual pages and folders shared with you outside your regular project list.

![Owner view of Night sky showing the project selector, Members button and Shared with me navigation.](images/teams/switch.png)
*The heading confirms which project will receive a new page or folder.*

Ask Ravi to open **Library** in his own session. He can select **Night sky** (1) and check his **editor** role below the listing (2). He can start a **New page** and save or activate a version. Only Owners manage membership.

![Ravi's separate session with Night sky selected and editor shown beneath the empty library.](images/teams/editor.png)
*The group membership gives Ravi editor access even without a direct entry for him.*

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

As the project owner, choose **Members** and expand **Project activity**. Open a recent change to see who made it and which people, groups or roles changed. In **Night sky**, the group gained the editor role. Use **Refresh activity** to check for newer changes. To verify a person's access today, use the [access check](sharing.md) on a page or folder.

![Recent project activity expanded to show the Night observers group gaining editor access.](images/teams/activity.png)
*Under Project activity (1), expand the membership change (2) to see who gained access.*

## Share ownership

A shared project can have multiple Owners. Each can change access, manage Trash and set the agent activation policy for the entire project. Your personal library has one Owner.

1. Open the shared project in **Library**. Choose **Members** and check Ada’s role. To rename a project, choose **Project settings**, edit **Project name** and select **Rename project**.
2. Under **Add a person or group**, choose **Ravi Shah** by name. Select **Owner** on his individual row. The group can remain an Editor.
3. Select **Save access** to see the effect of the proposed change. If your last sign-in was more than five minutes ago, sign in again and repeat the change.

![Members dialog showing both Ada and Ravi Shah as Owners alongside the Night observers group.](images/teams/ownership.png)
*Keep Ada as Owner (1), choose Owner for Ravi (2) and select Save access (3).*

In **Change project owners?**, compare **Owners before** with **Owners after**. Verify the account identifiers, especially if two people have the same display name. Check how many pages, folders, project members, direct grants and active links the new Owner will manage. The example project now contains a folder of observation logs and one page.

![Owner change preview for Night sky showing the current and proposed Owners and the project scope.](images/teams/owners.png)
*Compare the current Owners (1) with the proposed Owners (2). Check the scope (3) and your own role after saving (4) before you confirm (5). The example identifiers are masked.*

Choose **Back** to revise the list or **Save owner changes** to apply all membership changes together. Ask Ravi to reopen **Night sky** and verify that **Members** is available.

To hand over responsibility, give the new person ownership, then lower your own role or remove your entry. Leave at least one enabled Owner. Check **Your project role after saving**. If you give up ownership, only another Owner can restore it. Other grants still count. If no Owner is available, ask an administrator about [ownership recovery](recovery.md).

![Owner change confirmation warning Ada she will lose ownership if she becomes an Editor.](images/teams/demote.png)
*Check the role you’ll keep (1) and read the warning (2). Use Back (3) to revise the change or Save owner changes (4) to proceed.*

If the project or its membership changes while you’re checking the preview, Pages can stop the save. Choose **Reload members** to discard your unsaved choices and fetch the current list. Reapply the intended changes and check the updated preview before confirming.

![Owner change stopped after a new folder changed the scope of the project.](images/teams/reload.png)
*Read the warning (1), then reload the current membership (2) and start again.*

## Allow agent activation in shared projects

By default only people can activate versions in shared projects. Owners can choose a project, folder or page policy using **Agent activation**. A site-wide restriction takes priority. The warning below tells Ravi that Pages will keep his preference and use it if the restriction is lifted.

![Shared project policy with the authorized agents option selected and a site restriction warning.](images/teams/blocked.png)
*Check the selected policy (1), read the restriction (2) and save the preference (3) only if it should apply when allowed.*

An administrator can open **Settings → Site settings**. Under **Agent activation**, select **Allow agent activation in shared projects** and **Save activation policy**. Existing choices to allow agents can take effect immediately, so check them with the project Owners first.

![An administrator enabling agent activation for shared projects and preparing to save the site policy.](images/teams/policy.png)
*Allow the project Owners’ choices to take effect (1) and save this policy separately (2).*

Each Owner can [choose where agents may activate](accounts.md#choose-where-an-agent-can-activate). An agent still needs explicit activation permission, Editor access or higher and a separate activation request for its own new version. Clearing the site checkbox and saving blocks further agent activations in shared projects. Personal libraries keep their own settings.
