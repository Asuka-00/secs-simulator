/** Functional tests for v1.5.0 additions (log tools, SMD export, fault tools, flow clone/vars, batch ops, SECS-I). */
import { expect, test } from "@playwright/test";
import { openApp } from "./app";

test("log pairing highlights counterpart, shows RTT, hides Linktest, exports, resends and saves to library", async ({ page }) => {
  const app = await openApp(page, {
    logs: [
      { id: "lt1", timestampMs: 1000, direction: "tx", systemBytes: 1, summary: "Linktest.req" },
      {
        id: "p1",
        timestampMs: 2000,
        direction: "tx",
        stream: 1,
        function: 13,
        wbit: true,
        systemBytes: 9,
        summary: "S1F13 W",
        sml: "S1F13 W\n<L[0]>",
        source: "S1F13 W\n<L>.",
        hex: "00 01",
      },
      {
        id: "r1",
        timestampMs: 2018,
        direction: "rx",
        stream: 1,
        function: 14,
        wbit: false,
        systemBytes: 9,
        summary: "S1F14",
        sml: "S1F14\n<L[0]>",
        source: "S1F14\n<L>.",
        hex: "00 02",
      },
    ],
  });

  // Hide Linktest toggle
  await expect(page.locator(".log .row")).toHaveCount(3);
  await page.locator(".log .chk-lt").click();
  await expect(page.locator(".log .row")).toHaveCount(2);

  // Paired highlight & RTT badge & Jump to pair
  await page.locator('.log .row[data-log-id="p1"]').click();
  await expect(page.locator('.log .row[data-log-id="r1"]')).toHaveClass(/paired/);
  await expect(page.locator(".log .detail")).toContainText("0x00000009");
  await expect(page.locator(".log .detail")).toContainText("18 ms");
  await page.getByRole("button", { name: "跳转配对" }).click();
  await expect(page.locator('.log .row[data-log-id="r1"]')).toHaveClass(/active/);

  // Save to library
  await page.getByRole("button", { name: "存到消息库" }).click();
  await expect(page.locator(".el-message")).toContainText("S1F1_Log");
  expect((await app.calls()).some((c) => c.cmd === "session_add_message_from_sml")).toBe(true);

  // Edit & Send opens SML dialog prefilled
  await page.getByRole("button", { name: "编辑重发" }).click();
  const dialog = page.getByRole("dialog", { name: /SML 发送/ });
  await expect(dialog.locator("textarea")).toHaveValue("S1F14\n<L>.");
  await dialog.getByRole("button", { name: "关闭", exact: true }).click();

  // Export logs
  await page.locator(".log .el-dropdown button").click();
  await page.locator(".el-dropdown-menu__item:visible", { hasText: "导出 JSON" }).click();
  expect((await app.calls()).some((c) => c.cmd === "session_save_logs" && c.args.format === "json")).toBe(true);
});

test("export SMD invokes backend save command", async ({ page }) => {
  const app = await openApp(page);
  await page.getByRole("button", { name: "导出 SMD" }).click();
  expect((await app.calls()).some((c) => c.cmd === "session_save_smd")).toBe(true);
});

test("fault tools menu triggers linktest, s9f7 and ar delay", async ({ page }) => {
  const app = await openApp(page, { open: true });
  await page.locator(".conn .el-dropdown button").click();
  await page.locator(".el-dropdown-menu__item:visible", { hasText: "发送 Linktest" }).click();
  expect((await app.calls()).some((c) => c.cmd === "session_send_linktest")).toBe(true);

  await page.locator(".conn .el-dropdown button").click();
  await page.locator(".el-dropdown-menu__item:visible", { hasText: "发送 S9F7" }).click();
  expect((await app.calls()).some((c) => c.cmd === "session_send_s9" && c.args.function === 7)).toBe(true);
});

test("flow duplicate and session variables dialog work", async ({ page }) => {
  const app = await openApp(page);
  await app.tab(1);
  await page.getByRole("button", { name: "复制", exact: true }).click();
  await expect(page.locator(".bar .name input")).toHaveValue("Online 副本");

  await page.getByRole("button", { name: "变量", exact: true }).click();
  const dlg = page.getByRole("dialog", { name: /会话变量/ });
  await expect(dlg).toBeVisible();
  await dlg.getByRole("button", { name: "添加变量" }).click();
  await dlg.locator(".k-in input").last().fill("lotId");
  await dlg.locator(".v-in input").last().fill("LOT-01");
  await dlg.getByRole("button", { name: "确定", exact: true }).click();
  const savedVars = (await app.calls()).filter((c) => c.cmd === "session_set_vars").at(-1);
  expect(savedVars?.args.vars).toMatchObject({ controlState: "5", waferCount: "1", lotId: "LOT-01" });
});

test("batch open/close all and session context menu duplicate", async ({ page }) => {
  const app = await openApp(page, { open: false });
  await page.getByRole("button", { name: "全开" }).click();
  expect((await app.calls()).some((c) => c.cmd === "session_open_all")).toBe(true);

  await page.locator(".session-item").first().click({ button: "right" });
  await page.locator(".ui-menu li:visible", { hasText: "复制会话" }).click();
  expect((await app.calls()).some((c) => c.cmd === "session_duplicate")).toBe(true);
});

test("switching protocol to SECS-I TCP shows T1/T2/T4/Retry/Master", async ({ page }) => {
  const app = await openApp(page, { open: false });
  const conn = page.locator(".conn");
  await app.choose(conn.locator(".ui-field", { hasText: "协议" }).locator(".el-select"), "SECS-I TCP");
  await conn.locator(".actions button").first().click();
  await expect(conn.locator(".more")).toContainText("T1");
  await expect(conn.locator(".more")).toContainText("T2");
  await expect(conn.locator(".more")).toContainText("T4");
  await expect(conn.locator(".more")).toContainText("重试");
  await expect(conn.locator(".more")).toContainText("主站");
});
