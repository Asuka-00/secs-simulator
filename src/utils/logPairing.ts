/**
 * Pure transaction log helpers: SystemBytes pairing, RTT calculation, Linktest detection.
 * 纯日志辅助：按 SystemBytes 配对事务、计算往返耗时（RTT）、识别 Linktest 控制帧。
 */
import type { LogEntry } from "../types/session";

export interface LogPairInfo {
  pairId: string;
  role: "request" | "reply";
  rttMs: number;
}

export function isLinktestEntry(entry: LogEntry): boolean {
  if (entry.direction === "system" || entry.stream != null) return false;
  return entry.summary.toLowerCase().includes("linktest");
}

function controlRequestName(summary: string): string | null {
  const s = summary.trim().toLowerCase();
  if (s.endsWith(".req")) return s.slice(0, -4);
  return null;
}

function controlReplyName(summary: string): string | null {
  const s = summary.trim().toLowerCase();
  if (s.endsWith(".rsp")) return s.slice(0, -4);
  return null;
}

/**
 * Pair Primary↔Secondary DATA messages and Control .req↔.rsp frames by SystemBytes.
 * Returns a map from entry id → its paired counterpart id and RTT in ms.
 */
export function pairTransactions(entries: LogEntry[]): Map<string, LogPairInfo> {
  const pairs = new Map<string, LogPairInfo>();
  const pendingData = new Map<string, LogEntry>();
  const pendingCtrl = new Map<string, LogEntry>();

  for (const e of entries) {
    if (e.direction !== "tx" && e.direction !== "rx") continue;
    if (e.systemBytes == null) continue;
    const opp = e.direction === "tx" ? "rx" : "tx";

    if (e.stream != null && e.function != null) {
      if (e.function % 2 === 1) {
        if (e.wbit !== false) {
          pendingData.set(`${e.direction}:${e.stream}:${e.function}:${e.systemBytes}`, e);
        }
      } else if (e.function > 0) {
        const key = `${opp}:${e.stream}:${e.function - 1}:${e.systemBytes}`;
        const req = pendingData.get(key);
        if (req) {
          pendingData.delete(key);
          const rttMs = Math.max(0, e.timestampMs - req.timestampMs);
          pairs.set(req.id, { pairId: e.id, role: "request", rttMs });
          pairs.set(e.id, { pairId: req.id, role: "reply", rttMs });
        }
      }
      continue;
    }

    const reqCtrl = controlRequestName(e.summary);
    if (reqCtrl) {
      pendingCtrl.set(`${e.direction}:${reqCtrl}:${e.systemBytes}`, e);
      continue;
    }
    const rspCtrl = controlReplyName(e.summary);
    if (rspCtrl) {
      const key = `${opp}:${rspCtrl}:${e.systemBytes}`;
      const req = pendingCtrl.get(key);
      if (req) {
        pendingCtrl.delete(key);
        const rttMs = Math.max(0, e.timestampMs - req.timestampMs);
        pairs.set(req.id, { pairId: e.id, role: "request", rttMs });
        pairs.set(e.id, { pairId: req.id, role: "reply", rttMs });
      }
    }
  }
  return pairs;
}

export function formatSystemBytes(sys: number): string {
  return `0x${(sys >>> 0).toString(16).toUpperCase().padStart(8, "0")}`;
}
