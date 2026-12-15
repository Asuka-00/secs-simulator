/** Every screen, in both languages, at the smallest and the default window size. */
import { expect, test, type Page } from "@playwright/test";
import { openApp } from "./app";
import { auditLayout } from "./audit";

const sizes = [
  { width: 960, height: 600 }, // minWidth / minHeight in tauri.conf.json
  { width: 1280, height: 800 },
];

async function check(page: Page, screen: string) {
  await page.mouse.move(0, 0); // no hover tooltips
  await page.waitForTimeout(350); // dialog and dropdown transitions
  const faults = await page.evaluate(auditLayout);
  expect.soft(faults, screen).toEqual([]);
  if ((await page.evaluate(() => localStorage.getItem("secs-sim-locale"))) === "en-US") {
    // the language picker names Chinese in Chinese; nothing else should
    const untranslated = (await page.locator("body").innerText()).replaceAll("中文", "").match(/[一-龥]+/g);
    expect.soft(untranslated, `${screen}: Chinese text in the English UI`).toBeNull();
  }
}

const closeOverlay = async (page: Page) => {
  await page.keyboard.press("Escape");
  await expect(page.locator(".el-overlay:visible")).toHaveCount(0);
};

/** Alert boxes ignore Escape by design, so use the close button. */
const closeBox = async (page: Page) => {
  await page.locator(".el-message-box__headerbtn:visible").click();
  await expect(page.locator(".el-overlay:visible")).toHaveCount(0);
};

for (const locale of ["zh-CN", "en-US"]) {
  for (const size of sizes) {
    test.describe(`${locale} ${size.width}x${size.height}`, () => {
      test.use({ viewport: size });
      const options = { locale, longNames: true };

      test("messages tab, its menus and dialogs", async ({ page }) => {
        await openApp(page, options);
        await check(page, "connected, nothing selected");
        await page.locator(".lib .node.message").first().click();
        await check(page, "message selected");
        await page.locator(".lib .node.message").first().click({ button: "right" });
        await check(page, "context menu");
        await page.locator(".app-header").click({ position: { x: 5, y: 5 } });
        await page.locator(".log .row").nth(1).click();
        await check(page, "log detail selected");
        await page.locator(".conn .el-dropdown button").click();
        await check(page, "fault tools menu");
        await page.keyboard.press("Escape");
        await page.locator(".session-item").first().click({ button: "right" });
        await check(page, "session context menu");
        await page.locator(".app-header").click({ position: { x: 5, y: 5 } });
        for (const [i, screen] of ["sml dialog", "property dialog", "body dialog"].entries()) {
          await page.locator(".sel-actions button").nth(i).click();
          const dialog = page.locator(".el-dialog:visible");
          await expect(dialog).toBeVisible();
          const row = dialog.locator(".el-tree-node__content").first();
          if (screen === "body dialog" && (await row.count())) await row.click();
          await check(page, screen);
          await closeOverlay(page);
        }
      });

      test("connection form, header menus and message boxes", async ({ page }) => {
        await openApp(page, { ...options, open: false });
        await check(page, "closed session");
        await page.locator(".conn .actions button").first().click();
        await check(page, "more settings");
        const toggle = (await page.locator(".conn .more .el-switch").boundingBox())!;
        const seconds = (await page.locator(".conn .more .el-input-number").last().boundingBox())!;
        expect(Math.abs(toggle.y + toggle.height / 2 - (seconds.y + seconds.height / 2)), "linktest on one line").toBeLessThan(3);
        await page.locator(".app-header .el-dropdown button").click();
        await check(page, "scenario menu");
        await page.keyboard.press("Escape");
        await page.locator(".header-meta > button").nth(1).click();
        await check(page, "about");
        await closeBox(page);
        await page.locator(".session-item .rm").click();
        await check(page, "remove session");
        await closeOverlay(page);
        await page.locator('.app-header input[type="file"]').setInputFiles({
          name: "a-rather-long-shared-scenario-name.secs-scenario.json",
          mimeType: "application/json",
          // @ts-expect-error Buffer is Node's; there is no @types/node here
          buffer: Buffer.from("{}"),
        });
        await check(page, "import confirmation");
      });

      test("active connection, closed and open", async ({ page }) => {
        await openApp(page, { ...options, open: false, mode: "active" });
        await check(page, "active closed");
        await openApp(page, { ...options, open: true, mode: "active" });
        await check(page, "active open");
      });

      test("secs1 tcp connection, closed, more and open", async ({ page }) => {
        await openApp(page, { ...options, open: false, protocol: "secs1Tcp" });
        await check(page, "secs1 closed");
        await page.locator(".conn .actions button").first().click();
        await check(page, "secs1 more settings");
        await openApp(page, { ...options, open: true, protocol: "secs1Tcp" });
        await check(page, "secs1 open");
      });

      test("startup notice", async ({ page }) => {
        const path = "/Users/someone/Library/Application Support/com.example.secs-simulator/app-state.damaged-1.json";
        await openApp(page, { ...options, notice: { kind: "restored", path, error: "EOF while parsing" } });
        await check(page, "notice");
      });

      test("flow tab with every kind of node selected", async ({ page }) => {
        const app = await openApp(page, options);
        await app.tab(1);
        await check(page, "flow, nothing selected");
        const canvas = (await page.locator(".canvas").boundingBox())!;
        expect.soft(canvas.height, "canvas stays usable").toBeGreaterThanOrEqual(240);
        for (const id of ["t", "s", "b", "n", "w", "d", "v"]) {
          await app.node(id).dispatchEvent("click");
          await expect(app.insp).toBeVisible();
          await check(page, `node ${id}`);
        }
        await page.locator(".vue-flow__edge").first().dispatchEvent("click");
        await check(page, "edge selected");
        await app.emit({ type: "flow_failed", nodeId: "s", message: "T3 timeout waiting for the reply to S1F13" });
        await check(page, "failure banner");
        const banner = (await page.locator(".fail").boundingBox())!;
        const zoom = (await page.locator(".vue-flow__controls").boundingBox())!;
        expect.soft(banner.y + banner.height, "banner clear of the zoom buttons").toBeLessThanOrEqual(zoom.y);
        await page.locator(".flow-ws > .bar .el-dropdown button").hover();
        await page.waitForTimeout(400);
        await check(page, "preset menu");
        await page.locator(".app-header").click({ position: { x: 5, y: 5 } });
        await page.getByRole("button", { name: locale === "zh-CN" ? "变量" : "Vars", exact: true }).click();
        await expect(page.locator(".el-dialog:visible")).toBeVisible();
        await check(page, "session vars dialog");
        await closeOverlay(page);
      });
    });
  }
}

// the rules are only worth something if they fail on a broken page
test("the audit reports each kind of fault", async ({ page }) => {
  await page.setContent(`<style>button{height:24px;border:1px solid;padding:0}div{margin-bottom:60px}</style>
    <div style="display:flex;gap:8px"><button>tall</button><button style="height:30px">taller</button></div>
    <div style="display:flex;gap:8px"><button class="el-button">a</button><button class="el-button" style="margin-left:12px">b</button></div>
    <div style="display:flex"><button class="el-button">c</button><button class="el-button">d</button></div>
    <div style="position:relative;height:30px"><button>under</button><button style="position:absolute;left:0;top:0">over</button></div>
    <div style="width:40px;overflow:hidden;white-space:nowrap">a long label nobody can read</div>
    <div style="width:40px;white-space:nowrap">spilling out of its box</div>
    <div><button style="width:50px;height:48px">two words</button></div>
    <input style="width:30px" placeholder="much too long to fit">`);
  const faults = (await page.evaluate(auditLayout)).join("\n");
  for (const kind of [
    "not aligned",
    "extra margin",
    "buttons touch",
    "overlap",
    "text cut off",
    "text spills out",
    "wraps",
    "placeholder does not fit",
  ]) {
    expect.soft(faults).toContain(kind);
  }
});
