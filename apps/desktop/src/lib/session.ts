import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

import { IS_TAURI, IpcError } from "./ipc";
import { startDemoShell } from "./demoShell";
import type { HostKeyInfo } from "./types";

export interface ShellProfile {
  id: string;
  label: string;
  kind: string;
  program: string;
}

export interface SessionHandlers {
  onData: (bytes: Uint8Array) => void;
  onClosed: () => void;
}

export interface SessionHandle {
  write: (data: Uint8Array) => Promise<void>;
  resize: (cols: number, rows: number) => Promise<void>;
  ack: () => void;
  close: () => Promise<void>;
}

const encoder = new TextEncoder();

/** A jump hop a failure belongs to, so prompts name the right server. */
export interface HopRef {
  id: string;
  label: string;
  hostname: string;
  port: number;
}

export class SessionError extends Error {
  readonly code: string;
  readonly presented?: HostKeyInfo;
  readonly hop?: HopRef;

  constructor(code: string, message: string, presented?: HostKeyInfo, hop?: HopRef) {
    super(message);
    this.name = "SessionError";
    this.code = code;
    if (presented) this.presented = presented;
    if (hop) this.hop = hop;
  }
}

function toSessionError(error: unknown): SessionError {
  if (error instanceof IpcError) return new SessionError(error.code, error.message);
  const dto = error as {
    code?: string;
    message?: string;
    presented?: HostKeyInfo;
    hop?: HopRef;
  };
  if (dto && typeof dto === "object" && typeof dto.code === "string") {
    return new SessionError(dto.code, dto.message ?? "sesi gagal", dto.presented, dto.hop);
  }
  return new SessionError("unknown", error instanceof Error ? error.message : "sesi gagal");
}

export async function listShells(): Promise<ShellProfile[]> {
  if (!IS_TAURI) {
    return [
      { id: "demo-bash", label: "Demo shell (dev bridge)", kind: "custom", program: "/bin/sh" },
    ];
  }
  try {
    return await invoke<ShellProfile[]>("shells_list");
  } catch (error) {
    throw toSessionError(error);
  }
}

/** Opens a session. `password` and `hopPasswords` are used for this attempt only
 * and never stored. Hop passwords are keyed by host id. */
export async function openSshSession(
  hostId: string,
  cols: number,
  rows: number,
  password: string | null,
  hopPasswords: Record<string, string>,
  handlers: SessionHandlers,
): Promise<SessionHandle> {
  if (!IS_TAURI) {
    throw new SessionError(
      "dev_bridge",
      "Sesi SSH butuh aplikasi desktop. Di browser hanya terminal demo yang tersedia.",
    );
  }
  return openTauriSession(
    "session_open_ssh",
    { hostId, password, hopPasswords },
    cols,
    rows,
    handlers,
  );
}

export async function openLocalSession(
  profileId: string,
  cols: number,
  rows: number,
  handlers: SessionHandlers,
): Promise<SessionHandle> {
  if (!IS_TAURI) {
    return startDemoShell(profileId, handlers);
  }
  return openTauriSession("session_open_local", { profileId }, cols, rows, handlers);
}

async function openTauriSession(
  command: string,
  args: Record<string, unknown>,
  cols: number,
  rows: number,
  handlers: SessionHandlers,
): Promise<SessionHandle> {
  const channel = new Channel<ArrayBuffer>();
  channel.onmessage = (buffer) => {
    handlers.onData(new Uint8Array(buffer));
  };

  let id: string;
  try {
    id = await invoke<string>(command, { ...args, cols, rows, onData: channel });
  } catch (error) {
    throw toSessionError(error);
  }

  // The listener is registered after the session exists, and the unlisten
  // handle arrives asynchronously, so it is stored by reference.
  let unlisten: (() => void) | null = null;
  void listen<string>("session:closed", (event) => {
    if (event.payload === id) {
      unlisten?.();
      unlisten = null;
      handlers.onClosed();
    }
  }).then((fn) => {
    unlisten = fn;
  });

  return {
    write: (data) => invoke("session_write", { id, data: Array.from(data) }).then(() => undefined),
    resize: (cols, rows) => invoke("session_resize", { id, cols, rows }).then(() => undefined),
    ack: () => {
      void invoke("session_ack", { id }).catch(() => {});
    },
    close: async () => {
      unlisten?.();
      unlisten = null;
      await invoke("session_close", { id }).catch(() => undefined);
    },
  };
}

export async function trustHostKey(host: string, port: number, key: HostKeyInfo): Promise<void> {
  await invoke("hostkey_trust", {
    host,
    port,
    keyType: key.keyType,
    sha256: key.sha256,
    publicKey: key.publicKey,
  });
}

export function encode(input: string): Uint8Array {
  return encoder.encode(input);
}