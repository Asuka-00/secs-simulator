/**
 * Branch helpers: routes, and the message definition a branch can pick fields from.
 * 分支辅助：路由列表，以及可点选字段的消息定义。
 */
import type { BranchCase, BranchClause, FieldSet, FlowDef } from "../types/flow";
import type { BodyItem, PrefabMessage } from "../types/session";
import { ensureBodyTree } from "./secsBody";

export interface FlowSource {
  id: string;
  type?: string;
  data: Record<string, unknown>;
}

export interface FieldOption {
  value: string;
  label: string;
  name: string;
  disabled: boolean;
  children?: FieldOption[];
}

/** Routes of a branch node; legacy `{combinator, clauses}` reads as one route `then`. */
export function branchCases(data: Record<string, unknown>): BranchCase[] {
  const cases = data.cases as BranchCase[] | undefined;
  if (cases?.length) return cases;
  return [
    {
      id: "then",
      combinator: (data.combinator as BranchCase["combinator"]) ?? "and",
      clauses: (data.clauses as BranchClause[]) ?? [],
    },
  ];
}

/** Path "" reads the first value, which is what a fresh clause should do. */
export function newClause(from?: BranchClause): BranchClause {
  return from ? { ...from } : { field: "bodyPath", path: "", op: "eq", value: "0" };
}

const dir = (d: string) => (d.includes("H->E") || d.includes("H→E") ? "h2e" : "e2h");

/**
 * The catalog message a send node will transmit.
 * shortcut: skips the backend's role-based fallback; pass the role in if nodes without messageId appear.
 */
export function primaryOf(data: Record<string, unknown>, catalog: PrefabMessage[]) {
  const same = catalog.filter((m) => m.stream === data.stream && m.function === data.function);
  return (
    catalog.find((m) => m.id === data.messageId) ??
    same.find((m) => dir(m.direction) === dir(String(data.direction ?? ""))) ??
    same[0]
  );
}

/** Only a W-bit send gets a reply, so only it can time out or be judged. */
export function expectsReply(data: Record<string, unknown>, catalog: PrefabMessage[]): boolean {
  return primaryOf(data, catalog)?.wait ?? false;
}

export function isSource(node: FlowSource, catalog: PrefabMessage[]): boolean {
  if (node.type === "send") return expectsReply(node.data, catalog);
  if (node.type === "wait") return true;
  return node.type === "trigger" && node.data.kind === "onInbound";
}

/** Definition of the message a source node yields: the reply for sends, the inbound otherwise. */
export function resultMessage(node: FlowSource, catalog: PrefabMessage[]): PrefabMessage | undefined {
  if (node.type !== "send") {
    // the inbound trigger remembers which definition was picked
    const picked = catalog.find(
      (m) =>
        m.id === node.data.messageId &&
        m.stream === node.data.stream &&
        m.function === node.data.function,
    );
    if (picked) return picked;
    const same = catalog.filter((m) => m.stream === node.data.stream && m.function === node.data.function);
    return same.find((m) => ensureBodyTree(m.bodyTree, m.bodySml).length > 0) ?? same[0];
  }
  const primary = primaryOf(node.data, catalog);
  if (!primary) return undefined;
  const replies = catalog.filter(
    (m) =>
      m.pairName === primary.pairName &&
      m.stream === primary.stream &&
      m.function === primary.function + 1 &&
      dir(m.direction) !== dir(primary.direction),
  );
  return replies.find((m) => m.description === primary.description) ?? replies[0];
}

/** Body of a message as a pickable tree; values are backend paths ("." is the root item). */
export function fieldOptions(message: PrefabMessage | undefined): FieldOption[] {
  if (!message) return [];
  const build = (item: BodyItem, path: number[]): FieldOption => {
    const list = item.type.toUpperCase() === "L";
    const name = item.name?.trim() || (path.length ? `[${path.join(".")}]` : item.type);
    return {
      value: path.join(".") || ".",
      name,
      label: `${name} (${item.type})`,
      disabled: list,
      children: list ? (item.children ?? []).map((c, i) => build(c, [...path, i])) : undefined,
    };
  };
  const [root] = ensureBodyTree(message.bodyTree, message.bodySml);
  return root ? [build(root, [])] : [];
}

/** Pickable (non-list) fields, in the order the body lists them. */
export function leafFields(message: PrefabMessage | undefined): FieldOption[] {
  const walk = (o: FieldOption): FieldOption[] =>
    o.disabled ? (o.children ?? []).flatMap(walk) : [o];
  return fieldOptions(message).flatMap(walk);
}

/** How a source node is named in pickers. */
export function sourceLabel(
  node: FlowSource,
  catalog: PrefabMessage[],
  t: (key: string, named: Record<string, unknown>) => string,
): string {
  const own = `S${node.data.stream ?? "?"}F${node.data.function ?? "?"}`;
  if (node.type !== "send") return t("flow.sourceInbound", { sx: own });
  const reply = resultMessage(node, catalog);
  return t("flow.sourceReply", { from: own, to: reply ? `S${reply.stream}F${reply.function}` : "?" });
}

/** Upstream nodes whose message a branch can check, nearest first. */
export function branchSources(
  id: string,
  nodes: FlowSource[],
  edges: { source: string; target: string }[],
  catalog: PrefabMessage[],
): FlowSource[] {
  const seen = new Set<string>();
  const queue = [id];
  const out: FlowSource[] = [];
  while (queue.length) {
    const target = queue.shift()!;
    for (const e of edges) {
      if (e.target !== target || seen.has(e.source)) continue;
      seen.add(e.source);
      queue.push(e.source);
      const node = nodes.find((n) => n.id === e.source);
      if (node && isSource(node, catalog)) out.push(node);
    }
  }
  return out;
}

/** No field picked (or the legacy "ack"): the engine reads the first value of the body. */
const isFirstValue = (c: BranchClause) => c.field === "ack" || (c.field === "bodyPath" && !c.path);

/** The body field a clause reads, as the message definition names it. */
export function clauseField(
  c: BranchClause,
  sources: FlowSource[],
  catalog: PrefabMessage[],
): { path: string; name: string } | undefined {
  const node = c.nodeId ? sources.find((n) => n.id === c.nodeId) : sources[0];
  const queue = node ? fieldOptions(resultMessage(node, catalog)) : [];
  // depth-first, so the first leaf is the one the engine reads
  while (queue.length) {
    const o = queue.shift()!;
    if (isFirstValue(c) ? !o.disabled : o.value === c.path) return { path: o.value, name: o.name };
    queue.unshift(...(o.children ?? []));
  }
  return undefined;
}

/** Store the shown name on first-value clauses so the run log can use it too. */
export function labelFirstValues(
  data: Record<string, unknown>,
  sources: FlowSource[],
  catalog: PrefabMessage[],
): Record<string, unknown> {
  const label = (c: BranchClause) =>
    isFirstValue(c) ? { ...c, label: clauseField(c, sources, catalog)?.name } : c;
  const cases = data.cases as BranchCase[] | undefined;
  if (cases) {
    return { ...data, cases: cases.map((r) => ({ ...r, clauses: r.clauses.map(label) })) };
  }
  return { ...data, clauses: ((data.clauses as BranchClause[]) ?? []).map(label) };
}

const OPS = { eq: "=", ne: "≠", gt: ">", lt: "<", contains: "∋" } as const;

/** One condition as nodes show it, e.g. "RCMD = START". */
export function describeClause(
  c: BranchClause,
  sources: FlowSource[],
  catalog: PrefabMessage[],
  fallback: string,
): string {
  if (c.field === "var") {
    const name = c.path?.trim() || fallback;
    return `$${name} ${OPS[c.op]} ${c.value}`;
  }
  const field =
    c.field === "sxFy" || c.field === "sml"
      ? c.field
      : (clauseField(c, sources, catalog)?.name ?? ((c.field === "bodyPath" && c.path) || fallback));
  return `${field} ${OPS[c.op]} ${c.value}`;
}

/** Deep-clone a flow with fresh node/edge IDs and remapped internal references. */
export function cloneFlow(source: FlowDef, copyName: string): FlowDef {
  const newId = () =>
    typeof crypto !== "undefined" && typeof crypto.randomUUID === "function"
      ? crypto.randomUUID()
      : `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
  const idMap = new Map<string, string>();
  for (const n of source.nodes) {
    idMap.set(n.id, newId());
  }
  const remap = (id?: string) => (id ? (idMap.get(id) ?? id) : id);
  const remapClause = (c: BranchClause): BranchClause => ({
    ...c,
    nodeId: remap(c.nodeId),
  });
  const nodes = source.nodes.map((n) => {
    const data = JSON.parse(JSON.stringify(n.data)) as Record<string, unknown>;
    if (Array.isArray(data.sets)) {
      data.sets = (data.sets as FieldSet[]).map((s) => ({ ...s, nodeId: remap(s.nodeId) }));
    }
    if (Array.isArray(data.clauses)) {
      data.clauses = (data.clauses as BranchClause[]).map(remapClause);
    }
    if (Array.isArray(data.cases)) {
      data.cases = (data.cases as BranchCase[]).map((r) => ({
        ...r,
        clauses: r.clauses.map(remapClause),
      }));
    }
    if (typeof data.nodeId === "string") {
      data.nodeId = remap(data.nodeId);
    }
    return {
      id: idMap.get(n.id)!,
      type: n.type,
      position: { ...n.position },
      data,
    };
  });
  const edges = source.edges.map((e) => ({
    id: newId(),
    source: idMap.get(e.source) ?? e.source,
    target: idMap.get(e.target) ?? e.target,
    sourceHandle: e.sourceHandle,
    targetHandle: e.targetHandle,
  }));
  return {
    id: newId(),
    name: copyName,
    enabled: false,
    nodes,
    edges,
  };
}

/** Point an inbound trigger at a message; conditions of another message no longer apply. */
export function inboundPatch(
  data: Record<string, unknown>,
  m: Partial<PrefabMessage> & { id?: string },
): Record<string, unknown> {
  return {
    ...data,
    messageId: m.id,
    stream: m.stream,
    function: m.function,
    direction: m.direction,
    messageName: m.messageName,
    clauses: m.id === data.messageId ? data.clauses : [],
  };
}
