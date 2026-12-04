import { expect, test } from "@playwright/test";
import { openApp } from "./app";

test("a passive session asks for no IP and offers the addresses to connect to", async ({ page }) => {
  const app = await openApp(page, { open: false });
  const conn = page.locator(".conn");
  await expect(conn.getByText("对端 IP")).toHaveCount(0);
  await expect(conn.locator(".peers code")).toHaveText(["192.168.1.20:5001", "10.0.0.5:5001"]);
  await page.evaluate(() => {
    navigator.clipboard.writeText = async (text) => void ((window as any).__copied = text);
  });
  await conn.getByRole("button", { name: "复制 10.0.0.5:5001" }).click();
  expect(await page.evaluate(() => (window as any).__copied)).toBe("10.0.0.5:5001");

  // switching to active brings the field back with the stored value, and no hints
  await app.choose(conn.locator(".ui-field", { hasText: "模式" }).locator(".el-select"), "主动");
  await expect(conn.locator(".ui-field", { hasText: "对端 IP" }).locator("input")).toHaveValue("127.0.0.1");
  await expect(conn.locator(".peers")).toHaveCount(0);
  await expect(conn).not.toContainText("环回");
});

test("the addresses stay in one place once connected", async ({ page }) => {
  await openApp(page, { open: true });
  await expect(page.locator(".conn .peers code")).toHaveCount(2);
  await expect(page.locator(".conn")).toContainText("对端请连接");
});

test("says so when there is no LAN address", async ({ page }) => {
  await openApp(page, { lanIps: [] });
  await expect(page.locator(".conn .peers")).toHaveText("未检测到局域网地址");
});
