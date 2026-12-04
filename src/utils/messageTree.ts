/**
 * Build the message catalog list (one row per message + body preview).
 * 构建消息目录列表（每条消息一行 + 正文预览）。
 */
import type { BodyItem, PrefabMessage } from "../types/session";
import { sxFy } from "../types/session";
import { bodyItemLabel, ensureBodyTree } from "./secsBody";

export type TreeNodeKind = "message" | "body";

export interface MsgTreeNode {
  id: string;
  kind: TreeNodeKind;
  label: string;
  message?: PrefabMessage;
  children?: MsgTreeNode[];
}

/**
 * Order so each request is directly followed by its reply: stream, request function,
 * who starts the transaction, then request before reply. Descriptions often differ
 * between the two ("… Request" / "… Data"), so they only separate real variants:
 * several messages sharing one SxFy and direction (e.g. S6F11 events).
 */
export function sortTransactions(messages: PrefabMessage[]): PrefabMessage[] {
  const slot = (m: PrefabMessage) => `${m.stream}:${m.function}:${isHostToEquip(m.direction)}`;
  const count = new Map<string, number>();
  for (const m of messages) count.set(slot(m), (count.get(slot(m)) ?? 0) + 1);

  const request = (m: PrefabMessage) => m.function - (m.function % 2 === 0 ? 1 : 0);
  // a reply travels against its request
  const fromEquip = (m: PrefabMessage) =>
    Number(isHostToEquip(m.direction) !== (m.function % 2 === 1));
  const variant = (m: PrefabMessage) => (count.get(slot(m))! > 1 ? (m.description || "").trim() : "");

  return messages
    .slice()
    .sort(
      (a, b) =>
        a.stream - b.stream ||
        request(a) - request(b) ||
        fromEquip(a) - fromEquip(b) ||
        variant(a).localeCompare(variant(b), undefined, { numeric: true, sensitivity: "base" }) ||
        a.function - b.function,
    );
}

/** Display title: prefer Description when MessageName is just SxFy. */
export function messageTitle(m: PrefabMessage): string {
  const sx = sxFy(m);
  const desc = (m.description || "").trim();
  const name = (m.messageName || "").trim();
  if (desc && desc !== sx && desc !== name) return desc;
  if (name && name !== sx) return name;
  if (desc) return desc;
  if (name) return name;
  return sx;
}

function bodyPreviewNodes(m: PrefabMessage): MsgTreeNode[] {
  const tree = ensureBodyTree(m.bodyTree, m.bodySml ?? "");
  return tree.map((item, idx) => bodyItemToTreeNode(m, item, idx));
}

function bodyItemToTreeNode(m: PrefabMessage, item: BodyItem, idx: number): MsgTreeNode {
  const kids = (item.children ?? []).map((c, i) =>
    bodyItemToTreeNode(m, c, i),
  );
  return {
    id: `body:${m.id}:${item.id || idx}`,
    kind: "body",
    label: bodyItemLabel(item),
    message: m,
    children: kids.length ? kids : undefined,
  };
}

/** "S1F1 Are You There Request"; direction / W / AR are shown as marks, not text. */
export function messageLeafLabel(m: PrefabMessage): string {
  const sx = sxFy(m);
  const title = messageTitle(m);
  return title === sx ? sx : `${sx} ${title}`;
}

/** Flat list; each request is followed by its reply. */
export function buildMessageTree(messages: PrefabMessage[]): MsgTreeNode[] {
  return sortTransactions(messages).map((m) => {
    const bodyKids = bodyPreviewNodes(m);
    return {
      id: m.id,
      kind: "message" as const,
      label: messageLeafLabel(m),
      message: m,
      children: bodyKids.length ? bodyKids : undefined,
    };
  });
}

export function filterTree(nodes: MsgTreeNode[], q: string): MsgTreeNode[] {
  const query = q.trim().toLowerCase();
  if (!query) return nodes;

  const filterNode = (n: MsgTreeNode): MsgTreeNode | null => {
    if (n.kind === "body") {
      return n.label.toLowerCase().includes(query) ? n : null;
    }
    const selfHit =
      n.label.toLowerCase().includes(query) ||
      (n.message &&
        `${n.message.messageName} ${n.message.description} ${sxFy(n.message)} ${n.message.direction} ${directionText(n.message.direction)}`
          .toLowerCase()
          .includes(query));
    const kids = (n.children ?? [])
      .map(filterNode)
      .filter((x): x is MsgTreeNode => x !== null);
    if (selfHit || kids.length) {
      return { ...n, children: kids.length ? kids : n.children };
    }
    return null;
  };

  return nodes.map(filterNode).filter((x): x is MsgTreeNode => x !== null);
}

/** What lists show; data stores the equipment direction as "H<-E". */
export function directionText(direction: string): "H->E" | "E->H" {
  return isHostToEquip(direction) ? "H->E" : "E->H";
}

export function isHostToEquip(direction: string): boolean {
  return direction.includes("H->E") || direction.includes("H→E");
}
