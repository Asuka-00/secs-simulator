export const HSMS_PORT_IN_USE_CODE = "HSMS_PORT_IN_USE";
export const HSMS_PEER_UNSPECIFIED_CODE = "HSMS_PEER_UNSPECIFIED";

export interface ParsedAppError {
  raw: string;
  code: "hsmsPortInUse" | "hsmsPeerUnspecified" | "unknown";
  address?: string;
  port?: number;
  suggestedPort?: number;
}

export function errorMessage(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  if (typeof error === "object" && error !== null) {
    const value = error as { message?: unknown; error?: unknown };
    if (typeof value.message === "string") return value.message;
    if (typeof value.error === "string") return value.error;
    try {
      return JSON.stringify(error);
    } catch {
      return String(error);
    }
  }
  return String(error);
}

export function parseAppError(error: unknown): ParsedAppError {
  const raw = errorMessage(error);
  const match = raw.match(
    new RegExp(
      `${HSMS_PORT_IN_USE_CODE}\\|address=([^|]+)\\|port=(\\d+)\\|suggestedPort=(\\d+)`,
    ),
  );
  if (match) {
    return {
      raw,
      code: "hsmsPortInUse",
      address: match[1],
      port: Number(match[2]),
      suggestedPort: Number(match[3]),
    };
  }
  if (raw.includes(HSMS_PEER_UNSPECIFIED_CODE)) return { raw, code: "hsmsPeerUnspecified" };
  return { raw, code: "unknown" };
}

export function formatEndpoint(address: string, port: number): string {
  if (address.includes(":") && !address.startsWith("[")) {
    return `[${address}]:${port}`;
  }
  return `${address}:${port}`;
}
