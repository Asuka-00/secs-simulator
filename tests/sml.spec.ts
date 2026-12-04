import { expect, test } from "@playwright/test";
import { openApp } from "./app";

test("only SML that passed the check can be sent, and the text is kept", async ({ page }) => {
  const app = await openApp(page);
  await page.getByRole("button", { name: "SML 发送" }).click();
  const dialog = page.getByRole("dialog", { name: /SML 发送/ });
  const input = dialog.locator("textarea");
  const send = dialog.getByRole("button", { name: "发送", exact: true });
  await expect(send).toBeDisabled();
  await input.fill("S1F1 W");
  await expect(dialog.getByRole("status")).toContainText("not found end period");
  await expect(send).toBeDisabled();
  await input.fill("S1F1 W.");
  await expect(dialog.getByRole("status")).toContainText("并等待回复");
  await send.click();
  await expect(page.locator(".el-message")).toContainText("已发送 S1F1 W");
  const sent = (await app.calls()).filter((c) => c.cmd === "session_send_sml");
  expect(sent).toMatchObject([{ args: { id: "aaaaaaaa", sml: "S1F1 W." } }]);
  await dialog.getByRole("button", { name: "关闭", exact: true }).click();
  await page.getByRole("button", { name: "SML 发送" }).click();
  await expect(input).toHaveValue("S1F1 W.");
});

test("without a connection SML can be checked but not sent", async ({ page }) => {
  await openApp(page, { open: false });
  await page.getByRole("button", { name: "SML 发送" }).click();
  const dialog = page.getByRole("dialog", { name: /SML 发送/ });
  await dialog.locator("textarea").fill("S1F1.");
  await expect(dialog).toContainText("Selected 后才能发送");
  await expect(dialog.getByRole("button", { name: "发送", exact: true })).toBeDisabled();
});
