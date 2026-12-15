import assert from "node:assert/strict";

export async function capture({ page, figure }) {
  const button = (name) => page.getByRole("button", { name, exact: true });
  const click = (name) => button(name).click();
  const label = (name) => page.getByLabel(name, { exact: true });
  const panel = page.getByRole("dialog");
  const picture = (name, ...items) => figure(page, "accounts/" + name, items);

  await page.setViewportSize({ width: 940, height: 740 });
  await click("Unpin sidebar");
  await click("Management menu");
  await picture(
    "menu",
    button("Account and tokens"),
    button("Settings"),
    button("Sign out · Ada"),
  );
  await click("Account and tokens");
  await page.getByText("Guide", { exact: true }).waitFor();
  await page.locator("summary", { hasText: "Change password" }).click();
  const fields = page.locator("input[type=password]");
  assert.equal(await fields.count(), 2);
  for (const input of await fields.all())
    assert.equal(await input.inputValue(), "");
  await picture(
    "password",
    label("Current password"),
    label("New password"),
    button("Change password"),
  );
  await page.locator("summary", { hasText: "Change password" }).click();

  await page.setViewportSize({ width: 940, height: 940 });
  const storage=page.locator("summary",{hasText:"Storage and uploads"});
  await storage.click();
  await click("Refresh storage");
  await page.getByText(/Reserved for uploads/).waitFor();
  await picture("storage",storage,page.getByText(/Reserved for uploads/),button("Refresh storage"));
  await storage.click();
  await page.setViewportSize({ width: 940, height: 740 });
  await click("New token");
  await label("Token name").fill("Field guide updates");
  await label("Read published source and history").check();
  await picture(
    "permissions",
    label("Token name"),
    panel.locator(".columns"),
    panel
      .locator("div.stack")
      .filter({ has: page.getByRole("heading", { name: "Permissions" }) })
      .last(),
    button("Create token"),
  );
  await click("Create token");
  const input = label("Agent token");
  await input.waitFor();
  // Replace the entire rendered input before capture. Never copy, retrieve or
  // log the live credential. Revoke it immediately after closing the dialog.
  await input.evaluate((node) => {
    const masked = document.createElement("input");
    masked.className = node.className;
    masked.setAttribute("aria-label", "Agent token");
    masked.value = "••••••••  Hidden for this guide";
    masked.readOnly = true;
    node.replaceWith(masked);
  });
  assert(
    await input.evaluate(
      (node) => node.value === "••••••••  Hidden for this guide",
    ),
  );
  await picture("copy", button("Copy"), button("Done"));
  await click("Done");
  const row = page
    .locator(".row.block")
    .filter({ hasText: "Field guide updates" });
  await row.getByRole("button", {name: "Test connection"}).click();
  const command = label("Connection test command");
  assert.match(await command.inputValue(), /^pages check-connection --via direct --token-id [0-9a-f-]{36} --json$/);
  await figure(page, "accounts/test", [command, button("Copy")], ["left","right"]);
  await click("Done");
  await row.getByRole("button", { name: "Revoke" }).click();
  await picture("revoke", panel.locator("label"), button("Revoke token"));
  const revoke = page.waitForResponse((r) => r.url().endsWith("/revoke"));
  await click("Revoke token");
  assert.equal((await revoke).status(), 200);
  await row.getByText(/^Revoked /).waitFor();
  assert.equal(await row.getByRole("button", {name: "Test connection"}).count(),0);
  await page.reload();
  await row.getByText(/^Revoked /).waitFor();
  await picture(
    "account",
    button("New token"),
    row,
    page.locator("summary", { hasText: "Change password" }),
  );

  await click("Management menu");
  await click("Settings");
  await picture(
    "policy",
    page.locator("label").filter({ hasText: "New pages" }),
    page.locator("label").filter({ hasText: "Updates to existing pages" }),
    button("Save publishing policy"),
  );
  await page.setViewportSize({ width: 940, height: 940 });
  const settings = page
    .locator("form")
    .filter({ has: page.getByRole("heading", { name: "Site settings" }) });
  const toggles = settings.locator("label");
  await settings.scrollIntoViewIfNeeded();
  await picture(
    "site",
    toggles.nth(0),
    toggles.nth(1),
    toggles.nth(2),
    toggles.nth(3),
    button("Save site settings"),
  );
  await page.setViewportSize({ width: 940, height: 640 });
  await click("Activity");
  const entry = page.locator("details.audit").first();
  await entry.locator(":scope > summary").waitFor();
  await picture(
    "activity",
    page.getByRole("navigation", { name: "Settings" }),
    entry.locator(":scope > summary"),
    button("Refresh activity"),
  );
  await click("Diagnostics");
  const hash = page.locator("code.build-digest");
  await hash.waitFor();
  assert.match(await hash.innerText(),/^[0-9a-f]{64}$/);
  const refresh = page.waitForResponse(r => r.url().endsWith('/api/v1/admin/diagnostics'));
  await click("Refresh diagnostics");
  assert.equal((await refresh).status(),200);
  await page.getByText("Ready", {exact:true}).waitFor();
  await picture("diagnostics", hash, page.locator("dl.dependencies"), button("Refresh diagnostics"));
  await click("Management menu");
  await click("Sign out · Ada");
  await label("Username").waitFor();
}
