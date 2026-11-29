import { Channel, invoke } from "@tauri-apps/api/core";

import { IS_TAURI, IpcError } from "./ipc";

export type EntryKind = "file" | "directory" | "symlink" | "other";

export interface FileEntryDto {
  name: string;
  path: string;
  kind: EntryKind;
  size: number;
  mode: number | null;
  modifiedAt: number | null;
}

function normalize(error: unknown): IpcError {
  if (typeof error === "object" && error !== null && "message" in error) {
    const dto = error as { message?: unknown; code?: unknown };
    return new IpcError(String(dto.message ?? "operasi gagal"), String(dto.code ?? "unknown"));
  }
  return new IpcError(typeof error === "string" ? error : "operasi gagal");
}

/** SFTP needs a live SSH session, which the browser demo bridge cannot have. */
function requireShell(): void {
  if (!IS_TAURI) {
    throw new IpcError("SFTP hanya tersedia di aplikasi desktop.", "dev_bridge");
  }
}

async function call<T>(command: string, args: Record<string, unknown>): Promise<T> {
  requireShell();
  try {
    return await invoke<T>(command, args);
  } catch (error) {
    throw normalize(error);
  }
}

export const sftp = {
  list: (sessionId: string, path: string) =>
    call<FileEntryDto[]>("sftp_list", { sessionId, path }),

  /** `null` means the path does not exist, which is how the upload flow knows
   * whether it is about to overwrite something. */
  stat: (sessionId: string, path: string) =>
    call<FileEntryDto | null>("sftp_stat", { sessionId, path }),

  mkdir: (sessionId: string, path: string) =>
    call<null>("sftp_mkdir", { sessionId, path }),

  rename: (sessionId: string, from: string, to: string) =>
    call<null>("sftp_rename", { sessionId, from, to }),

  remove: (sessionId: string, path: string, directory: boolean) =>
    call<null>("sftp_remove", { sessionId, path, directory }),

  download: (sessionId: string, remotePath: string, localPath: string, onProgress: (bytes: number) => void) => {
    const channel = new Channel<number>();
    channel.onmessage = onProgress;
    return call<number>("sftp_download", { sessionId, remotePath, localPath, onProgress: channel });
  },

  upload: (sessionId: string, localPath: string, remotePath: string, onProgress: (bytes: number) => void) => {
    const channel = new Channel<number>();
    channel.onmessage = onProgress;
    return call<number>("sftp_upload", { sessionId, localPath, remotePath, onProgress: channel });
  },
};

/** `a/b/` + `c` -> `a/b/c`, and `/` + `c` -> `/c`. */
export function joinPath(directory: string, name: string): string {
  if (directory === "/") return `/${name}`;
  return `${directory.replace(/\/+$/, "")}/${name}`;
}

export function parentPath(path: string): string {
  if (path === "/" || path === "") return "/";
  const trimmed = path.replace(/\/+$/, "");
  const cut = trimmed.lastIndexOf("/");
  return cut <= 0 ? "/" : trimmed.slice(0, cut);
}

export function baseName(path: string): string {
  const clean = path.replace(/\/+$/, "");
  const cut = clean.lastIndexOf("/");
  return cut < 0 ? clean : clean.slice(cut + 1);
}