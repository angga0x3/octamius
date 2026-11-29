import { create } from "zustand";

import { api, IpcError, IS_TAURI } from "./lib/ipc";
import { listShells, type ShellProfile } from "./lib/session";
import type {
  GroupDto,
  GroupInput,
  HostDto,
  HostInput,
  KeyDto,
  KeyImportInput,
  TunnelDto,
  TunnelInput,
} from "./lib/types";
import { applyAccent, applyTheme } from "./theme";

export type View = "hosts" | "keychain" | "tunnels" | "snippets" | "settings";
export type Mode = "board" | "map";
export type Status = "loading" | "locked" | "uninitialised" | "unlocked";
export type ToastKind = "ok" | "info" | "warn" | "err";

export type SessionStatus = "connecting" | "online" | "closed" | "error";

export interface Tab {
  id: string;
  kind: "home" | "plan" | "session";
  hostId?: string;
  sessionKind?: "ssh" | "local";
  profileId?: string;
  title: string;
  color: string;
  status?: SessionStatus;
}

export interface Toast {
  id: number;
  kind: ToastKind;
  text: string;
}

export interface HostFormState {
  open: boolean;
  hostId: string | null;
  prefill: Partial<HostInput> | null;
}

interface AppState {
  status: Status;
  hosts: HostDto[];
  groups: GroupDto[];
  keys: KeyDto[];
  tunnels: TunnelDto[];
  query: string;
  lineFilter: string | null;
  tagFilter: string | null;
  mode: Mode;
  view: View;
  selectedHostId: string | null;
  paletteOpen: boolean;
  hostForm: HostFormState;
  lineForm: boolean;
  tabs: Tab[];
  activeTabId: string;
  theme: string;
  accent: string;
  shells: ShellProfile[];
  /// Whether the file panel is open, per session tab id.
  filesOpen: Record<string, boolean>;
  toasts: Toast[];
  busy: boolean;

  boot: () => Promise<void>;
  createVault: (password: string) => Promise<string>;
  unlock: (password: string) => Promise<void>;
  lock: () => Promise<void>;
  refresh: () => Promise<void>;
  selectHost: (id: string | null) => void;
  setQuery: (query: string) => void;
  setLineFilter: (id: string | null) => void;
  setTagFilter: (tag: string | null) => void;
  setMode: (mode: Mode) => void;
  setView: (view: View) => void;
  togglePalette: (open?: boolean) => void;
  openHostForm: (hostId?: string | null, prefill?: Partial<HostInput> | null) => void;
  closeHostForm: () => void;
  setLineForm: (open: boolean) => void;
  saveHost: (input: HostInput) => Promise<void>;
  deleteHost: (id: string) => Promise<void>;
  createGroup: (input: GroupInput) => Promise<void>;
  generateKey: (label: string) => Promise<KeyDto>;
  importKey: (input: KeyImportInput) => Promise<KeyDto>;
  deleteKey: (id: string) => Promise<void>;
  loadTunnels: () => Promise<void>;
  startTunnel: (input: TunnelInput) => Promise<TunnelDto>;
  stopTunnel: (id: string) => Promise<void>;
  openPlan: (hostId: string) => void;
  activateTab: (id: string) => void;
  closeTab: (id: string) => void;
  loadShells: () => Promise<void>;
  openSessionTab: (hostId: string) => void;
  openLocalTab: (profile: ShellProfile) => void;
  setTabStatus: (id: string, status: SessionStatus) => void;
  toggleFiles: (id: string, open?: boolean) => void;
  setTheme: (name: string) => void;
  setAccent: (name: string) => void;
  toast: (kind: ToastKind, text: string) => void;
}

let toastSeq = 0;

const HOME_TAB: Tab = { id: "home", kind: "home", title: "Beranda", color: "var(--acc)" };

function message(error: unknown): string {
  if (error instanceof IpcError) return error.message;
  if (error instanceof Error) return error.message;
  return "operasi gagal";
}

export const useStore = create<AppState>()((set, get) => ({
  status: "loading",
  hosts: [],
  groups: [],
  keys: [],
  tunnels: [],
  query: "",
  lineFilter: null,
  tagFilter: null,
  mode: "board",
  view: "hosts",
  selectedHostId: null,
  paletteOpen: false,
  hostForm: { open: false, hostId: null, prefill: null },
  lineForm: false,
  tabs: [HOME_TAB],
  activeTabId: "home",
  theme: "Ink",
  accent: "lime",
  shells: [],
  filesOpen: {},
  toasts: [],
  busy: false,

  boot: async () => {
    applyTheme(get().theme);
    applyAccent(get().accent);
    try {
      const vault = await api.vaultStatus();
      if (!vault.initialised) set({ status: "uninitialised" });
      else set({ status: vault.unlocked ? "unlocked" : "locked" });
      if (vault.unlocked) await get().refresh();
    } catch (error) {
      set({ status: "locked" });
      get().toast("err", message(error));
    }
  },

  createVault: async (password) => {
    set({ busy: true });
    try {
      const created = await api.vaultCreate(password);
      await get().refresh();
      set({ status: "unlocked" });
      return created.recoveryPhrase;
    } finally {
      set({ busy: false });
    }
  },

  unlock: async (password) => {
    set({ busy: true });
    try {
      await api.vaultUnlock(password);
      await get().refresh();
      set({ status: "unlocked" });
      get().toast("ok", "Vault terbuka.");
    } finally {
      set({ busy: false });
    }
  },

  lock: async () => {
    await api.vaultLock();
    set({
      status: "locked",
      hosts: [],
      groups: [],
      keys: [],
      tunnels: [],
      tabs: [HOME_TAB],
      activeTabId: "home",
      view: "hosts",
      paletteOpen: false,
      hostForm: { open: false, hostId: null, prefill: null },
      selectedHostId: null,
      filesOpen: {},
    });
  },

  refresh: async () => {
    const [groups, hosts, keys] = await Promise.all([
      api.groupsList(),
      api.hostsList(),
      api.keysList(),
    ]);
    set((state) => ({
      groups,
      hosts,
      keys,
      selectedHostId:
        state.selectedHostId && hosts.some((host) => host.id === state.selectedHostId)
          ? state.selectedHostId
          : (hosts[0]?.id ?? null),
    }));
  },

  selectHost: (id) => set({ selectedHostId: id }),
  setQuery: (query) => set({ query }),
  setLineFilter: (id) => set({ lineFilter: id, tagFilter: null }),
  setTagFilter: (tag) => set({ tagFilter: tag }),
  setMode: (mode) => set({ mode }),
  setView: (view) => set({ view, activeTabId: "home", paletteOpen: false }),

  togglePalette: (open) =>
    set((state) => ({ paletteOpen: open ?? !state.paletteOpen })),

  openHostForm: (hostId = null, prefill = null) =>
    set({ hostForm: { open: true, hostId, prefill } }),

  closeHostForm: () => set({ hostForm: { open: false, hostId: null, prefill: null } }),

  setLineForm: (open) => set({ lineForm: open }),

  saveHost: async (input) => {
    try {
      await api.hostUpsert(input);
      await get().refresh();
      set({ hostForm: { open: false, hostId: null, prefill: null } });
      get().toast("ok", `Host ${input.label} disimpan.`);
    } catch (error) {
      get().toast("err", message(error));
    }
  },

  deleteHost: async (id) => {
    try {
      await api.hostDelete(id);
      await get().refresh();
      get().toast("info", "Host dihapus.");
    } catch (error) {
      get().toast("err", message(error));
    }
  },

  createGroup: async (input) => {
    try {
      const group = await api.groupCreate(input);
      set((state) => ({ groups: [...state.groups, group], lineForm: false, lineFilter: group.id }));
      get().toast("ok", `Line ${input.name} dibuat.`);
    } catch (error) {
      get().toast("err", message(error));
    }
  },

  generateKey: async (label) => {
    const key = await api.keyGenerate({ label });
    set((state) => ({ keys: [...state.keys, key] }));
    get().toast("ok", `Kunci ${key.label} dibuat.`);
    return key;
  },

  importKey: async (input) => {
    const key = await api.keyImport(input);
    set((state) => ({ keys: [...state.keys, key] }));
    get().toast("ok", `Kunci ${key.label} diimpor.`);
    return key;
  },

  deleteKey: async (id) => {
    try {
      await api.keyDelete(id);
      set((state) => ({ keys: state.keys.filter((key) => key.id !== id) }));
      get().toast("info", "Kunci dihapus.");
    } catch (error) {
      get().toast("err", message(error));
    }
  },

  loadTunnels: async () => {
    try {
      set({ tunnels: await api.tunnelList() });
    } catch {
      // A poll during a lock or a dead bridge is not worth a toast; the view
      // shows its own empty state.
      set({ tunnels: [] });
    }
  },

  startTunnel: async (input) => {
    const tunnel = await api.tunnelStart(input);
    set((state) => ({ tunnels: [...state.tunnels, tunnel] }));
    const where =
      tunnel.kind === "dynamic"
        ? "SOCKS5"
        : `${tunnel.targetHost}:${tunnel.targetPort}`;
    get().toast("ok", `Tunnel ${tunnel.bindAddress} → ${where}.`);
    return tunnel;
  },

  stopTunnel: async (id) => {
    try {
      await api.tunnelStop(id);
      set((state) => ({ tunnels: state.tunnels.filter((tunnel) => tunnel.id !== id) }));
      get().toast("info", "Tunnel dihentikan.");
    } catch (error) {
      get().toast("err", message(error));
    }
  },

  openPlan: (hostId) => {
    const host = get().hosts.find((row) => row.id === hostId);
    if (!host) return;
    const existing = get().tabs.find((tab) => tab.kind === "plan" && tab.hostId === hostId);
    if (existing) {
      set({ activeTabId: existing.id });
      return;
    }
    const group = get().groups.find((row) => row.id === host.groupId);
    const tab: Tab = {
      id: `plan-${hostId}`,
      kind: "plan",
      hostId,
      title: host.label,
      color: group?.color ?? "var(--acc)",
    };
    set((state) => ({ tabs: [...state.tabs, tab], activeTabId: tab.id }));
  },

  activateTab: (id) => set({ activeTabId: id }),

  closeTab: (id) =>
    set((state) => {
      if (id === "home") return state;
      const index = state.tabs.findIndex((tab) => tab.id === id);
      const tabs = state.tabs.filter((tab) => tab.id !== id);
      const fallback = tabs[Math.max(0, index - 1)] ?? HOME_TAB;
      return {
        tabs,
        activeTabId: state.activeTabId === id ? fallback.id : state.activeTabId,
      };
    }),

  loadShells: async () => {
    try {
      const shells = await listShells();
      set({ shells });
    } catch (error) {
      set({ shells: [] });
      get().toast("warn", message(error));
    }
  },

  openSessionTab: (hostId) => {
    const host = get().hosts.find((row) => row.id === hostId);
    if (!host) return;
    const group = get().groups.find((row) => row.id === host.groupId);
    const tab: Tab = {
      id: `sess-${crypto.randomUUID()}`,
      kind: "session",
      sessionKind: "ssh",
      hostId,
      title: host.label,
      color: group?.color ?? "var(--acc)",
      status: "connecting",
    };
    set((state) => ({ tabs: [...state.tabs, tab], activeTabId: tab.id }));
  },

  openLocalTab: (profile) => {
    const tab: Tab = {
      id: `sess-${crypto.randomUUID()}`,
      kind: "session",
      sessionKind: "local",
      profileId: profile.id,
      title: profile.label,
      color: "var(--cyan)",
      status: "connecting",
    };
    set((state) => ({ tabs: [...state.tabs, tab], activeTabId: tab.id }));
  },

  setTabStatus: (id, status) => {
    set((state) => ({
      tabs: state.tabs.map((tab) => (tab.id === id ? { ...tab, status } : tab)),
    }));
  },

  toggleFiles: (id, open) => {
    set((state) => ({
      filesOpen: { ...state.filesOpen, [id]: open ?? !state.filesOpen[id] },
    }));
  },

  setTheme: (name) => {
    applyTheme(name);
    set({ theme: name });
  },

  setAccent: (name) => {
    applyAccent(name);
    set({ accent: name });
  },

  toast: (kind, text) => {
    const id = ++toastSeq;
    set((state) => ({ toasts: [...state.toasts.slice(-3), { id, kind, text }] }));
    setTimeout(() => {
      set((state) => ({ toasts: state.toasts.filter((toast) => toast.id !== id) }));
    }, 3800);
  },
}));

export const BRIDGE = IS_TAURI ? "tauri" : "demo";

export function hostById(hosts: HostDto[], id: string | null | undefined): HostDto | undefined {
  return id ? hosts.find((host) => host.id === id) : undefined;
}

export function groupOf(groups: GroupDto[], host: HostDto): GroupDto | undefined {
  return groups.find((group) => group.id === host.groupId);
}