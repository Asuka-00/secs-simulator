/** Pure helpers; no browser needed. */
import { expect, test } from "@playwright/test";
import { branchCases, clauseField, inboundPatch, leafFields, resultMessage } from "../src/utils/flowBranch";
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
