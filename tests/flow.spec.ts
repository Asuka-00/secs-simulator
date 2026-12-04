import { expect, test } from "@playwright/test";
import { openApp } from "./app";

test("only messages that expect a reply get a timeout outlet", async ({ page }) => {
  const app = await openApp(page);
  await app.tab(1);
  await expect(app.node("s").locator('[data-handleid="timeout"]')).toHaveCount(1);
  await expect(app.node("w").locator(".timeout-tag")).toHaveAttribute("title", "timeout");
  await expect(app.node("n").locator('[data-handleid="timeout"]')).toHaveCount(1);
  await expect(app.node("b")).toContainText("COMMACK = 0");
  expect(app.errors).toEqual([]);
});

test("an inbound trigger takes its message from the library, with conditions", async ({ page }) => {
  const app = await openApp(page);
  await app.tab(1);
  await app.node("t").click();
  await app.choose(app.insp.locator(".el-select").first(), "入站消息");
  await app.choose(app.insp.locator(".ui-field .el-select"), "Host Command Send");
  await app.insp.getByRole("button", { name: "加条件" }).click();
  await app.insp.locator(".clause input").last().fill("START");
  expect(await app.data("t")).toMatchObject({
    kind: "onInbound",
    stream: 2,
    function: 41,
    clauses: [{ value: "START", label: "RCMD" }],
  });
  await expect(app.node("t")).toContainText("RCMD = START");
});

test("a send node sets fields to the time or to a received value", async ({ page }) => {
  const app = await openApp(page);
  await app.tab(1);
  await app.node("n").click();
  await app.insp.getByRole("button", { name: "加赋值" }).click();
  const source = app.insp.locator(".set .el-select").nth(1);
  await app.choose(source, "当前时间");
  expect((await app.data("n")).sets).toMatchObject([{ label: "DATAID", now: true }]);
  await app.choose(source, "取自S1F14");
  const [set] = (await app.data("n")).sets;
  expect(set).toMatchObject({ nodeId: "s", fromPath: "0" });
  expect(set.now).toBeUndefined();
  await expect(app.node("n")).toContainText("赋值 DATAID");
});

test("branch routes can be added and removed", async ({ page }) => {
  const app = await openApp(page);
  await app.tab(1);
  await app.node("b").click();
  await app.insp.getByRole("button", { name: "加一路分支" }).click();
  await app.insp.locator(".route").nth(1).locator("input").last().fill("1");
  expect((await app.data("b")).cases.map((c: any) => c.clauses[0].value)).toEqual(["0", "1"]);
  await expect(app.node("b").locator(".vue-flow__handle.source")).toHaveCount(3);
  await app.insp.locator(".route").nth(1).getByRole("button", { name: "删除此路" }).click();
  expect((await app.data("b")).cases).toHaveLength(1);
});

test("a failed node stays marked, across tabs, until it succeeds", async ({ page }) => {
  const app = await openApp(page);
  await app.tab(1);
  await app.emit({ type: "flow_progress", nodeId: "s", message: "running" });
  await app.emit({ type: "flow_failed", nodeId: "s", message: "T3 timeout" });
  await app.emit({ type: "flow_done", message: "T3 timeout" });
  const failed = page.locator(".vue-flow__node.is-failed");
  await expect(failed).toHaveAttribute("data-id", "s");
  await expect(page.locator(".fail")).toContainText("S1F13：T3 timeout");
  await app.tab(0);
  await app.tab(1);
  await expect(failed).toHaveAttribute("data-id", "s");
  await app.emit({ type: "flow_progress", nodeId: "s", message: "ok" });
  await expect(failed).toHaveCount(0);
});

test("deleting a node with its edges can be undone", async ({ page }) => {
  const app = await openApp(page);
  await app.tab(1);
  const undo = page.getByRole("button", { name: "撤销删除" });
  await expect(undo).toBeDisabled();
  await app.node("s").click();
  await page.keyboard.press("Backspace");
  await expect(app.node("s")).toHaveCount(0);
  await expect(page.locator(".vue-flow__edge")).toHaveCount(1);
  await page.keyboard.press("Control+z");
  await expect(app.node("s")).toHaveCount(1);
  await expect(page.locator(".vue-flow__edge")).toHaveCount(3);
  expect((await app.saved()).edges).toHaveLength(3);
});

test("the flow tab keeps its flow, and an edit made just before leaving", async ({ page }) => {
  const app = await openApp(page);
  await app.tab(1);
  await app.choose(page.locator(".flow-sel"), "Second");
  await app.tab(0);
  await app.tab(1);
  await expect(page.locator(".vue-flow__node")).toHaveAttribute("data-id", "t2");
  await page.locator(".name input").fill("Renamed");
  await app.tab(0);
  await expect
    .poll(async () => (await app.calls()).filter((c) => c.cmd === "session_set_flows").at(-1))
    .toMatchObject({ args: { flows: [{}, { name: "Renamed" }] } });
});

test("with the log open the palette still keeps its filter in place", async ({ page }) => {
  const app = await openApp(page);
  await app.tab(1);
  await expect(page.locator(".flow-log")).toContainText("open passive");
  await expect(page.locator(".pal input")).toBeInViewport();
  expect(await page.locator(".pal").evaluate((el) => el.scrollHeight - el.clientHeight)).toBe(0);
});
