/** Pure helpers; no browser needed. */
import { expect, test } from "@playwright/test";
import { branchCases, clauseField, cloneFlow, describeClause, inboundPatch, leafFields, resultMessage } from "../src/utils/flowBranch";
import { formatSystemBytes, isLinktestEntry, pairTransactions } from "../src/utils/logPairing";
import enUS from "../src/i18n/locales/en-US";
import zhCN from "../src/i18n/locales/zh-CN";
import { directionText, sortTransactions } from "../src/utils/messageTree";
import { messages } from "./catalog";

const byId = (id: string) => messages.find((m) => m.id === id)!;
const sendNode = { id: "s", type: "send", data: { messageId: "s1f13-h", stream: 1, function: 13 } };

test("a two-way branch from older flows reads as one route", () => {
  const [only, ...rest] = branchCases({ combinator: "or", clauses: [] });
  expect(only).toMatchObject({ id: "then", combinator: "or" });
  expect(rest).toHaveLength(0);
});

test("a send node is judged on its reply, and an unpicked field means the first one", () => {
  expect(resultMessage(sendNode, messages)?.id).toBe("s1f14-e");
  const field = clauseField({ field: "ack", op: "eq", value: "0" }, [sendNode], messages);
  expect(field).toEqual({ path: "0", name: "COMMACK" });
});

test("only non-list fields can be set", () => {
  expect(leafFields(byId("s6f11-e")).map((f) => f.name)).toEqual(["DATAID", "CEID", "CLOCK"]);
  expect(leafFields(byId("s6f12-h")).map((f) => f.value)).toEqual(["."]);
});

test("changing the trigger message drops conditions on the old one", () => {
  const data = { kind: "onInbound", messageId: "s2f41-h", clauses: [{}] };
  expect(inboundPatch(data, byId("s2f41-h")).clauses).toHaveLength(1);
  expect(inboundPatch(data, byId("s1f13-h")).clauses).toEqual([]);
});

test("each reply follows its request", () => {
  const order = sortTransactions([...messages].reverse()).map((m) => `S${m.stream}F${m.function}`);
  expect(order).toEqual(["S1F13", "S1F14", "S2F41", "S2F42", "S6F11", "S6F12"]);
  expect(directionText("H<-E")).toBe("E->H");
});

test("both languages have the same texts and placeholders", () => {
  const flatten = (tree: object, prefix = ""): [string, string][] =>
    Object.entries(tree).flatMap(([key, value]) =>
      typeof value === "string" ? [[prefix + key, value]] : flatten(value, `${prefix}${key}.`),
    );
  const shape = (tree: object) =>
    flatten(tree)
      .map(([key, text]) => `${key} ${(text.match(/\{\w+\}/g) ?? []).sort().join("")}`)
      .sort();
  expect(shape(enUS)).toEqual(shape(zhCN));
  expect(flatten(enUS).filter(([key, text]) => /[一-龥]/.test(text) && !key.endsWith(".zh"))).toEqual([]);
});

test("log pairing matches primary/secondary and control req/rsp with RTT", () => {
  const entries = [
    { id: "lt1", timestampMs: 100, direction: "tx" as const, systemBytes: 1, summary: "Linktest.req" },
    { id: "lt2", timestampMs: 112, direction: "rx" as const, systemBytes: 1, summary: "Linktest.rsp" },
    { id: "p1", timestampMs: 200, direction: "tx" as const, stream: 1, function: 13, wbit: true, systemBytes: 2, summary: "S1F13 W" },
    { id: "r1", timestampMs: 225, direction: "rx" as const, stream: 1, function: 14, wbit: false, systemBytes: 2, summary: "S1F14" },
  ];
  expect(isLinktestEntry(entries[0])).toBe(true);
  expect(isLinktestEntry(entries[2])).toBe(false);
  expect(formatSystemBytes(255)).toBe("0x000000FF");
  const pairs = pairTransactions(entries);
  expect(pairs.get("lt1")).toEqual({ pairId: "lt2", role: "request", rttMs: 12 });
  expect(pairs.get("p1")).toEqual({ pairId: "r1", role: "request", rttMs: 25 });
  expect(pairs.get("r1")).toEqual({ pairId: "p1", role: "reply", rttMs: 25 });
});

test("cloneFlow creates fresh IDs and remaps edges and node references", () => {
  const src = {
    id: "f1",
    name: "Orig",
    enabled: true,
    nodes: [
      { id: "t", type: "trigger" as const, position: { x: 0, y: 0 }, data: { kind: "manual" } },
      { id: "s", type: "send" as const, position: { x: 0, y: 100 }, data: { stream: 1, function: 13, sets: [{ path: "0", nodeId: "t", fromPath: "." }] } },
      { id: "b", type: "branch" as const, position: { x: 0, y: 200 }, data: { cases: [{ id: "then", combinator: "and", clauses: [{ nodeId: "s", field: "bodyPath", path: "0", op: "eq", value: "0" }] }] } },
    ],
    edges: [
      { id: "e1", source: "t", target: "s" },
      { id: "e2", source: "s", target: "b" },
    ],
  };
  const copy = cloneFlow(src, "Orig Copy");
  expect(copy.id).not.toBe(src.id);
  expect(copy.enabled).toBe(false);
  expect(copy.name).toBe("Orig Copy");
  const [nt, ns, nb] = copy.nodes;
  expect(nt.id).not.toBe("t");
  expect(copy.edges[0]).toMatchObject({ source: nt.id, target: ns.id });
  expect((ns.data.sets as any[])[0].nodeId).toBe(nt.id);
  expect((nb.data.cases as any[])[0].clauses[0].nodeId).toBe(ns.id);
  expect(describeClause({ field: "var", path: "waferCount", op: "lt", value: "25" }, [], messages, "?")).toBe("$waferCount < 25");
});
