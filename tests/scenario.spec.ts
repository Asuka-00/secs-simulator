import { expect, test } from "@playwright/test";
import { openApp } from "./app";

// @ts-expect-error Buffer is Node's; there is no @types/node here
const file = { name: "shared.secs-scenario.json", mimeType: "application/json", buffer: Buffer.from('{"sessions":[]}') };
const scenarioCommands = async (app: Awaited<ReturnType<typeof openApp>>) =>
  (await app.calls()).map((c) => c.cmd).filter((c) => /^scenario_|app_save_state/.test(c));

test("export says where the file went", async ({ page }) => {
  await openApp(page);
  await page.getByRole("button", { name: "场景" }).click();
  await page.getByRole("menuitem", { name: "导出到下载目录" }).click();
  await expect(page.locator(".el-message-box")).toContainText("/Users/test/Downloads/secs-1");
});

test("import backs up the current setup first, then replaces and saves it", async ({ page }) => {
  const app = await openApp(page, { open: false });
  await app.tab(1); // leaving the flow editor must not write old flows over the imported ones
  await page.waitForTimeout(700);
  const before = (await app.calls()).length;
  await page.locator('.app-header input[type="file"]').setInputFiles(file);
  await page.locator(".el-message-box").getByRole("button", { name: "确定" }).click();
  await expect(page.locator(".el-message")).toContainText("已备份到");
  const after = (await app.calls()).slice(before).map((c) => c.cmd);
  expect(after.filter((c) => /^scenario_|app_save_state|session_set_flows/.test(c))).toEqual([
    "scenario_save",
    "scenario_import",
    "app_save_state",
  ]);
});

test("import is refused while a session is open", async ({ page }) => {
  const app = await openApp(page, { open: true });
  await page.locator('.app-header input[type="file"]').setInputFiles(file);
  await expect(page.locator(".el-message")).toContainText("请先关闭");
  expect(await scenarioCommands(app)).toEqual([]);
});

test("a damaged settings file is reported at startup", async ({ page }) => {
  await openApp(page, { notice: { kind: "restored", path: "/data/app-state.damaged-1.json", error: "EOF" } });
  await expect(page.locator(".el-message-box")).toContainText("app-state.damaged-1.json");
});

test("a session row works from the keyboard, and removing does not select", async ({ page }) => {
  const app = await openApp(page, { open: false });
  const count = async (cmd: string) => (await app.calls()).filter((c) => c.cmd === cmd).length;
  await expect(page.locator("button button")).toHaveCount(0);
  const picked = await count("session_get_logs");
  await page.getByRole("button", { name: "删除会话 Equip" }).focus();
  await page.keyboard.press("Enter");
  await expect(page.locator(".el-message-box")).toContainText("确定删除此会话");
  expect(await count("session_get_logs")).toBe(picked);
  await page.locator(".el-message-box").getByRole("button", { name: "取消" }).click();
  await expect(page.locator(".el-message-box")).toBeHidden();
  await page.locator(".session-item .pick").focus();
  await page.keyboard.press("Enter");
  await expect.poll(() => count("session_get_logs")).toBe(picked + 1);
  expect(await count("session_remove")).toBe(0);
});
