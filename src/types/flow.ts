/** Vue Flow graph persisted on a session. */

export type FlowNodeType = "trigger" | "send" | "delay" | "wait" | "branch" | "setVar";
export type TriggerKind = "manual" | "onSelected" | "onInbound" | "interval";
export type BranchField = "sxFy" | "ack" | "bodyPath" | "sml" | "var";
export type BranchOp = "eq" | "ne" | "gt" | "lt" | "contains";
export type SetVarOp = "set" | "inc" | "dec" | "copy";

export interface FlowPos {
  x: number;
  y: number;
}

export interface BranchClause {
  nodeId?: string;
  field: BranchField;
  path?: string;
  op: BranchOp;
  value: string;
  /** Picked field name, shown on the node and in the run log. */
  label?: string;
}

export interface BranchCase {
  /** Outlet handle id; "then" for the first route of older flows. */
  id: string;
  combinator: "and" | "or";
  clauses: BranchClause[];
}

export interface TriggerData {
  kind: TriggerKind;
  stream?: number;
  function?: number;
  intervalMs?: number;
  /** Inbound only: the picked definition (names the fields) and the conditions on its body. */
  messageId?: string;
  messageName?: string;
  direction?: string;
  combinator?: "and" | "or";
  clauses?: BranchClause[];
}

/** A field of the outgoing body: fixed `value`, the time, a variable, or copied from what `nodeId` received. */
export interface FieldSet {
  path: string;
  value: string;
  /** Send the local time instead of `value`. */
  now?: boolean;
  /** Read from a session variable. */
  varName?: string;
  nodeId?: string;
  fromPath?: string;
  /** Picked field name, shown on the node and in errors. */
  label?: string;
}

export interface SetVarData {
  name: string;
  op: SetVarOp;
  value: string;
  nodeId?: string;
  fromPath?: string;
}

export interface SendData {
  sets?: FieldSet[];
  messageId?: string;
  stream?: number;
  function?: number;
  direction?: string;
  messageName?: string;
}

export interface DelayData {
  ms: number;
}

export interface WaitData {
  stream: number;
  function: number;
  timeoutMs: number;
}

export interface BranchData {
  cases?: BranchCase[];
  /** Legacy two-way form. */
  combinator?: "and" | "or";
  clauses?: BranchClause[];
}

export type FlowNodeData =
  | TriggerData
  | SendData
  | DelayData
  | WaitData
  | BranchData
  | SetVarData;

export interface FlowCanvasNode {
  id: string;
  type: FlowNodeType;
  position: FlowPos;
  data: Record<string, unknown>;
  class?: string;
}

export interface FlowCanvasEdge {
  id: string;
  source: string;
  target: string;
  sourceHandle?: string | null;
  targetHandle?: string | null;
}

export interface FlowDef {
  id: string;
  name: string;
  enabled: boolean;
  nodes: FlowCanvasNode[];
  edges: FlowCanvasEdge[];
}

export interface FlowTick {
  sessionId: string;
  type: "flow_progress" | "flow_done";
  flowId?: string;
  nodeId?: string;
  message?: string;
}

export const FLOW_DND = "application/secs-flow";
