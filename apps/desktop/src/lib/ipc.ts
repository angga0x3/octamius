import { invoke } from "@tauri-apps/api/core";

import { demoCall } from "./demoBridge";
import type {
  CreatedVault,
  GroupDto,
  GroupInput,
  HostDto,
  HostInput,
  KeyDto,
  KeyGenerateInput,
  KeyImportInput,
  TunnelDto,
  TunnelInput,
  VaultStatus,
} from "./types";

/** True when the page is running inside the Tauri shell. Outside it, the same
 * interface is served by an in-memory bridge so the UI can be developed and
 * reviewed in a browser. The status bar says which one is active. */
export const IS_TAURI =
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in (window as unknown as Record<string, unknown>);

export class IpcError extends Error {
  readonly code: string;

  constructor(message: string, code = "unknown") {
    super(message);
    this.name = "IpcError";
    this.code = code;
  }
}

function normalize(error: unknown): IpcError {
  if (typeof error === "object" && error !== null && "message" in error) {
    const dto = error as { message?: unknown; code?: unknown };
    return new IpcError(String(dto.message ?? "operasi gagal"), String(dto.code ?? "unknown"));
  }
  return new IpcError(typeof error === "string" ? error : "operasi gagal");
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  if (!IS_TAURI) return demoCall(command, args) as Promise<T>;
  try {
    return await invoke<T>(command, args);
  } catch (error) {
    throw normalize(error);
  }
}

export const api = {
  vaultStatus: () => call<VaultStatus>("vault_status"),
  vaultCreate: (password: string) => call<CreatedVault>("vault_create", { password }),
  vaultUnlock: (password: string) => call<null>("vault_unlock", { password }),
  vaultLock: () => call<null>("vault_lock"),
  groupsList: () => call<GroupDto[]>("groups_list"),
  groupCreate: (input: GroupInput) => call<GroupDto>("group_create", { input }),
  hostsList: (query?: string) => call<HostDto[]>("hosts_list", { query: query ?? null }),
  hostUpsert: (input: HostInput) => call<HostDto>("host_upsert", { input }),
  hostDelete: (id: string) => call<null>("host_delete", { id }),
  keysList: () => call<KeyDto[]>("keys_list"),
  keyGenerate: (input: KeyGenerateInput) => call<KeyDto>("key_generate", { input }),
  keyImport: (input: KeyImportInput) => call<KeyDto>("key_import", { input }),
  keyDelete: (id: string) => call<null>("key_delete", { id }),
  tunnelList: () => call<TunnelDto[]>("tunnel_list"),
  tunnelStart: (input: TunnelInput) =>
    call<TunnelDto>("tunnel_start", {
      sessionId: input.sessionId,
      kind: input.kind,
      targetHost: input.targetHost ?? null,
      targetPort: input.targetPort ?? null,
      bindHost: input.bindHost ?? null,
      bindPort: input.bindPort ?? null,
    }),
  tunnelStop: (id: string) => call<null>("tunnel_stop", { id }),
};