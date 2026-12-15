/** Opens the app with a mocked Tauri backend and offers the page helpers the specs share. */
import { expect, type Locator, type Page } from "@playwright/test";
import type { FlowDef } from "../src/types/flow";
import { messages } from "./catalog";

const send = (id: string, messageId: string, x: number, y: number, sets?: unknown[]) => {
  const m = messages.find((c) => c.id === messageId)!;
  const data = { messageId, stream: m.stream, function: m.function, direction: m.direction, messageName: m.messageName };
  return { id, type: "send" as const, position: { x, y }, data: { ...data, ...(sets && { sets }) } };
};

/** trigger → S1F13 → branch → S6F11, plus an unconnected wait node, and a second flow. */
export const flows: FlowDef[] = [
  {
    id: "f1",
    name: "Online",
    enabled: false,
    nodes: [
      { id: "t", type: "trigger", position: { x: 80, y: 0 }, data: { kind: "manual" } },
      send("s", "s1f13-h", 80, 120),
      { id: "b", type: "branch", position: { x: 80, y: 240 }, data: { combinator: "and", clauses: [{ field: "ack", op: "eq", value: "0" }] } },
      send("n", "s6f11-e", 80, 380),
      { id: "d", type: "delay", position: { x: 440, y: 260 }, data: { ms: 500 } },
      { id: "w", type: "wait", position: { x: 440, y: 120 }, data: { stream: 6, function: 11, timeoutMs: 5000 } },
      { id: "v", type: "setVar", position: { x: 440, y: 380 }, data: { name: "waferCount", op: "inc", value: "1" } },
    ],
    edges: [
      { id: "e1", source: "t", target: "s" },
      { id: "e2", source: "s", target: "b" },
      { id: "e3", source: "b", target: "n", sourceHandle: "then" },
    ],
  },
  {
    id: "f2",
    name: "Second",
    enabled: false,
    nodes: [{ id: "t2", type: "trigger", position: { x: 80, y: 0 }, data: { kind: "manual" } }],
    edges: [],
  },
];

export interface Call {
  cmd: string;
  args: Record<string, unknown>;
}

interface Options {
  open?: boolean;
  notice?: unknown;
  locale?: string;
  /** Names long enough to show what truncates, wraps or overflows. */
  longNames?: boolean;
  mode?: "active" | "passive";
  protocol?: "hsmsSs" | "secs1Tcp";
  lanIps?: string[];
  logs?: Record<string, unknown>[];
}

export async function openApp(page: Page, options: Options = {}) {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.addInitScript(
    ({ messages, flows, open, notice, locale, longNames, mode, protocol, lanIps, logs }) => {
      const long = " of the etch chamber on production line three";
      if (longNames) {
        messages[0].messageName += long;
        flows[0].name += long;
      }
      localStorage.setItem("secs-sim-theme", "light");
      localStorage.setItem("secs-sim-locale", locale);
      const w = window as any;
      w.__calls = [];
      w.__flows = flows;
      w.__vars = { controlState: "5", waferCount: "1" };
      const callbacks: ((payload: unknown) => void)[] = [];
      const listeners: number[] = [];
      w.__emit = (payload: unknown) =>
        listeners.forEach((id) => callbacks[id]({ event: "session-event", id: 1, payload }));
      const config = {
        name: longNames ? `Equip${long}` : "Equip",
        protocol,
        role: "equipment",
        mode,
        ip: "127.0.0.1",
        port: 5001,
        sessionId: 10,
        t1: 0.5,
        t2: 10,
        t3: 45,
        t4: 45,
        t5: 10,
        t6: 5,
        t7: 10,
        t8: 5,
        secs1Retry: 3,
        secs1Master: false,
        linktestEnabled: false,
        linktestSeconds: 30,
        rebindIfPassive: true,
        arDelayMs: 0,
        mdln: "SECS-SIM",
        softrev: "1.5.0",
        clockType: "a16",
      };
      const replies: Record<string, unknown> = {
        session_list: [{ id: "aaaaaaaa", name: longNames ? `Equip${long}` : "Equip", open, hsmsState: open ? "Selected" : "NotConnected" }],
        session_get_config: config,
        session_get_logs: logs,
        session_get_catalog: { source: "test", messages },
        session_running_flows: [],
        session_send_sml: { summary: "S1F1 W" },
        session_save_logs: "/Users/test/Downloads/Equip-logs-1.txt",
        session_save_smd: "/Users/test/Downloads/Equip-1.SMD",
        session_send_linktest: true,
        session_send_separate: null,
        session_send_s9: null,
        session_set_ar_delay: null,
        session_duplicate: { id: "bbbbbbbb", name: "Equip Copy", open: false, hsmsState: "NotConnected" },
        session_open_all: [{ id: "aaaaaaaa", name: "Equip", open: true, hsmsState: "Selected" }],
        session_close_all: [{ id: "aaaaaaaa", name: "Equip", open: false, hsmsState: "NotConnected" }],
        app_local_ipv4: lanIps,
        app_load_notice: notice,
        scenario_save: "/Users/test/Downloads/secs-1.secs-scenario.json",
        scenario_import: 1,
        "plugin:app|version": "1.5.0",
      };
      w.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
      w.__TAURI_INTERNALS__ = {
        transformCallback: (fn: (p: unknown) => void) => callbacks.push(fn) - 1,
        invoke: async (cmd: string, args: any) => {
          w.__calls.push({ cmd, args: JSON.parse(JSON.stringify(args ?? {})) });
          if (cmd === "plugin:event|listen") {
            if (args.event === "session-event") listeners.push(args.handler);
            return 1;
          }
          // stands in for the Rust parser: a period at the end, or an error
          if (cmd === "sml_parse") {
            if (!args.text.trim().endsWith(".")) throw "SML: not found end period";
            return { summary: "S1F1 W", wbit: true };
          }
          if (cmd === "session_set_flows") w.__flows = JSON.parse(JSON.stringify(args.flows));
          if (cmd === "session_get_flows") return w.__flows;
          if (cmd === "session_get_vars") return w.__vars;
          if (cmd === "session_set_vars") {
            w.__vars = JSON.parse(JSON.stringify(args.vars ?? {}));
            return w.__vars;
          }
          if (cmd === "session_add_message_from_sml") {
            const added = {
              id: "from-log-1",
              messageName: "S1F1_Log",
              description: "",
              pairName: "S1F1",
              stream: 1,
              function: 1,
              direction: "H->E",
              wait: true,
              autoReply: false,
              noLogging: false,
              bodySml: "",
              bodyTree: [],
            };
            return { message: added, catalog: { source: "test", messages: [...messages, added] } };
          }
          return replies[cmd] ?? null;
        },
      };
    },
    {
      messages,
      flows,
      open: options.open ?? true,
      notice: options.notice ?? null,
      locale: options.locale ?? "zh-CN",
      longNames: options.longNames ?? false,
      mode: options.mode ?? "passive",
      protocol: options.protocol ?? "hsmsSs",
      lanIps: options.lanIps ?? ["192.168.1.20", "10.0.0.5"],
      logs: options.logs ?? [
        { id: "1", timestampMs: 1000, direction: "system", summary: "open passive" },
        {
          id: "2",
          timestampMs: 2000,
          direction: "tx",
          stream: 1,
          function: 13,
          wbit: true,
          systemBytes: 7,
          summary: "S1F13 W",
          sml: "S1F13 W\n<L[0]>",
          source: "S1F13 W\n<L>.",
          hex: "00 00 00 0C 00 0A 81 0D 00 00 00 00 00 07 01 00",
        },
        {
          id: "3",
          timestampMs: 2015,
          direction: "rx",
          stream: 1,
          function: 14,
          wbit: false,
          systemBytes: 7,
          summary: "S1F14",
          sml: "S1F14\n<L[2]>\n  <B[1] 00>\n  <L[0]>",
          source: "S1F14\n<L\n  <B 0x00>\n  <L>\n>.",
          hex: "00 00 00 11 00 0A 01 0E 00 00 00 00 00 07 01 02 21 01 00 01 00",
        },
      ],
    },
  );
  await page.goto("/");
  await expect(page.locator(".tab-bar")).toBeVisible();

  const insp = page.locator(".side");
  const node = (id: string) => page.locator(`.vue-flow__node[data-id="${id}"]`);
  const calls = () => page.evaluate(() => (window as any).__calls as Call[]);
  /** Node data as last written to the backend. */
  const saved = async () => {
    await page.waitForTimeout(700); // past the save debounce
    return (await page.evaluate(() => (window as any).__flows as FlowDef[]))[0];
  };
  return {
    errors,
    insp,
    node,
    calls,
    saved,
    data: async (id: string) => (await saved()).nodes.find((n) => n.id === id)!.data as any,
    /** 0 = messages, 1 = flow */
    tab: async (index: number) => {
      await page.locator(".tab-bar button").nth(index).click();
      if (index === 1) await expect(page.locator(".vue-flow__node").first()).toBeVisible();
    },
    choose: async (select: Locator, option: string) => {
      await select.click();
      await page.locator(".el-select-dropdown__item:visible", { hasText: option }).first().click();
    },
    emit: (event: Record<string, unknown>) =>
      page.evaluate((e) => (window as any).__emit(e), { sessionId: "aaaaaaaa", flowId: "f1", ...event }),
  };
}
