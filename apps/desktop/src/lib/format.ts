import type { HostDto } from "./types";

/** The command a user would paste into a normal terminal. This is the app's
 * promise: whatever Lintas stores must be reproducible outside Lintas. */
export function sshCommand(host: HostDto, jumps: HostDto[] = []): string {
  const parts = ["ssh"];
  if (host.port !== 22) parts.push("-p", String(host.port));
  if (jumps.length > 0) {
    parts.push("-J", jumps.map((j) => (j.port === 22 ? j.hostname : `${j.hostname}:${j.port}`)).join(","));
  }
  const user = host.username?.trim();
  parts.push(user ? `${user}@${host.hostname}` : host.hostname);
  return parts.join(" ");
}

export function address(host: HostDto): string {
  const user = host.username?.trim();
  const port = host.port !== 22 ? `:${host.port}` : "";
  return `${user ? `${user}@` : ""}${host.hostname}${port}`;
}

const UNITS = ["B", "KB", "MB", "GB", "TB"];

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return "0 B";
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < UNITS.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const digits = value >= 100 || unit === 0 ? 0 : 1;
  return `${value.toFixed(digits)} ${UNITS[unit]}`;
}

export function formatRelative(timestamp: number | null, now = Date.now()): string {
  if (timestamp === null) return "belum pernah";
  const seconds = Math.max(0, Math.round((now - timestamp) / 1000));
  if (seconds < 60) return "baru saja";
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return `${minutes} menit lalu`;
  const hours = Math.round(minutes / 60);
  if (hours < 24) return `${hours} jam lalu`;
  const days = Math.round(hours / 24);
  if (days < 30) return `${days} hari lalu`;
  return new Date(timestamp).toLocaleDateString("id-ID", { day: "numeric", month: "short", year: "numeric" });
}

/** Subsequence match used by the palette. Returns a score so better matches rank
 * first, and -1 when the candidate does not match at all. */
export function fuzzyScore(query: string, candidate: string): number {
  const q = query.trim().toLowerCase();
  const c = candidate.toLowerCase();
  if (q.length === 0) return 0;
  if (c.startsWith(q)) return 1000 - c.length;
  const contiguous = c.indexOf(q);
  if (contiguous >= 0) return 500 - contiguous;

  let cursor = 0;
  let score = 0;
  for (const ch of q) {
    const found = c.indexOf(ch, cursor);
    if (found < 0) return -1;
    score += found === cursor ? 4 : 1;
    cursor = found + 1;
  }
  return score;
}

/** `user@host:port` typed into the palette or the quick connect field. */
export function parseTarget(input: string): { username: string | null; hostname: string; port: number } | null {
  const trimmed = input.trim();
  if (trimmed.length === 0) return null;
  const match = /^(?:([\w.+-]+)@)?(\[[^\]]+\]|[^\s:@]+)(?::(\d{1,5}))?$/.exec(trimmed);
  if (!match) return null;
  const rawHost = match[2] ?? "";
  const bracketed = rawHost.startsWith("[");
  const hostname = rawHost.replace(/^\[|\]$/g, "");
  if (hostname.length === 0) return null;
  // A bare hostname cannot contain these; inside brackets an IPv6 literal can.
  if (!bracketed && (hostname.includes("@") || hostname.includes(":"))) return null;
  const port = match[3] ? Number(match[3]) : 22;
  if (!Number.isInteger(port) || port < 1 || port > 65535) return null;
  return { username: match[1] ?? null, hostname, port };
}

export function groupCode(name: string): string {
  const cleaned = name.trim();
  return cleaned.length === 0 ? "?" : cleaned[0]!.toUpperCase();
}