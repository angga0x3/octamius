import { groupCode } from "./format";
import type { GroupDto, HostDto, HostInput, KeyDto, KeyGenerateInput, KeyImportInput } from "./types";

/** In-memory stand-in used when the UI runs in a browser instead of the Tauri
 * shell. Nothing here is persisted, and the status bar labels it as a dev
 * bridge so a demo dataset is never mistaken for a real vault. */

const LINES: Array<{ name: string; code: string; color: string }> = [
  { name: "Production", code: "P", color: "#ff5b24" },
  { name: "Staging", code: "S", color: "#ffb224" },
  { name: "Development", code: "D", color: "#59d8ff" },
  { name: "Personal", code: "X", color: "#b59cff" },
];

interface DemoState {
  initialised: boolean;
  unlocked: boolean;
  groups: GroupDto[];
  hosts: HostDto[];
  keys: KeyDto[];
}

const state: DemoState = {
  initialised: true,
  unlocked: false,
  groups: [],
  hosts: [],
  keys: [],
};

function seed(): void {
  if (state.groups.length > 0) return;
  state.groups = LINES.map((line, index) => ({
    id: `g${index + 1}`,
    parentId: null,
    name: line.name,
    code: line.code,
    color: line.color,
    sortOrder: index,
  }));
  const at = (hoursAgo: number) => Date.now() - hoursAgo * 3_600_000;
  state.keys = [
    {
      id: "k1",
      label: "deploy-ed25519",
      algorithm: "ssh-ed25519",
      publicKey:
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGWa1qUEtDtmSdpIcOU+qEYZg05kXpO4aWC2DL29LDMU",
      fingerprint: "SHA256:5XmUMrvqw8XpDefWGMqu6tw8Drqd8YcYtdbo2k4odgo",
      hasPassphrase: false,
      createdAt: at(800),
    },
    {
      id: "k2",
      label: "laptop-lama",
      algorithm: "ssh-ed25519",
      publicKey:
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAICWEi1ktmHX9sT3+VbHejbkwnqKjfcE20nUpS0H0pFrS",
      fingerprint: "SHA256:b3Y0Pk1vB0m5Zbq9m2Xr7sJ4c8Qd1nT6uW0yL3hF5kE",
      hasPassphrase: true,
      createdAt: at(1200),
    },
  ];

  const rows: Array<Omit<HostDto, "id">> = [
    { groupId: "g1", label: "prod-web-01", hostname: "10.20.1.11", port: 22, username: "deploy", authMethod: "key", keyId: "k1", tags: ["web", "nginx"], jumpHostIds: [], lastConnectedAt: at(2) },
    { groupId: "g1", label: "prod-web-02", hostname: "10.20.1.12", port: 22, username: "deploy", authMethod: "key", keyId: "k1", tags: ["web", "nginx"], jumpHostIds: [], lastConnectedAt: at(26) },
    { groupId: "g1", label: "prod-db-01", hostname: "10.20.2.5", port: 22, username: "dba", authMethod: "key", keyId: "k1", tags: ["postgres"], jumpHostIds: ["h4"], lastConnectedAt: at(70) },
    { groupId: "g1", label: "bastion", hostname: "bastion.lintas.dev", port: 22, username: "andi", authMethod: "keyboard_interactive", keyId: null, tags: ["jump"], jumpHostIds: [], lastConnectedAt: at(2) },
    { groupId: "g2", label: "staging-api", hostname: "staging.api.internal", port: 22, username: "ubuntu", authMethod: "agent", keyId: null, tags: ["api", "docker"], jumpHostIds: [], lastConnectedAt: at(1) },
    { groupId: "g3", label: "dev-sandbox", hostname: "192.168.56.11", port: 2222, username: "vagrant", authMethod: "key", keyId: "k2", tags: ["sandbox"], jumpHostIds: [], lastConnectedAt: at(96) },
    { groupId: "g4", label: "vps-sgp", hostname: "139.59.104.17", port: 22, username: "root", authMethod: "key", keyId: "k2", tags: ["vpn", "docker"], jumpHostIds: [], lastConnectedAt: at(24) },
    { groupId: "g4", label: "mikrotik-core", hostname: "192.168.88.1", port: 22, username: "admin", authMethod: "password", keyId: null, tags: ["network"], jumpHostIds: [], lastConnectedAt: null },
  ];
  state.hosts = rows.map((row, index) => ({ ...row, id: `h${index + 1}` }));
}

let counter = 1000;
const nextId = (prefix: string) => `${prefix}${++counter}`;

function wait(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

export async function demoCall(command: string, args?: Record<string, unknown>): Promise<unknown> {
  seed();
  switch (command) {
    case "vault_status":
      return { initialised: state.initialised, unlocked: state.unlocked };
    case "vault_create": {
      await wait(500);
      state.initialised = true;
      state.unlocked = true;
      return { recoveryPhrase: "DEMO-KEY-NOT-A-REAL-RECOVERY-KEY" };
    }
    case "vault_unlock": {
      const password = String(args?.password ?? "");
      await wait(600);
      if (password.length === 0) throw { code: "bad_password", message: "Master password wajib diisi." };
      state.unlocked = true;
      return null;
    }
    case "vault_lock":
      state.unlocked = false;
      return null;
    case "groups_list":
      return state.groups;
    case "group_create": {
      const input = args?.input as { name: string; code: string; color: string };
      const group: GroupDto = {
        id: nextId("g"),
        parentId: null,
        name: input.name,
        code: input.code || groupCode(input.name),
        color: input.color,
        sortOrder: state.groups.length,
      };
      state.groups = [...state.groups, group];
      return group;
    }
    case "hosts_list": {
      const query = (args?.query as string | null) ?? null;
      if (!query) return state.hosts;
      const needle = query.toLowerCase();
      return state.hosts.filter((host) =>
        `${host.label} ${host.hostname} ${host.username ?? ""} ${host.tags.join(" ")}`
          .toLowerCase()
          .includes(needle),
      );
    }
    case "host_upsert": {
      const input = args?.input as HostInput;
      const existing = input.id ? state.hosts.find((host) => host.id === input.id) : undefined;
      const host: HostDto = {
        id: existing?.id ?? nextId("h"),
        groupId: input.groupId,
        label: input.label,
        hostname: input.hostname,
        port: input.port,
        username: input.username,
        authMethod: input.authMethod,
        keyId: input.keyId,
        tags: input.tags,
        jumpHostIds: input.jumpHostIds,
        lastConnectedAt: existing?.lastConnectedAt ?? null,
      };
      state.hosts = existing
        ? state.hosts.map((row) => (row.id === host.id ? host : row))
        : [...state.hosts, host];
      return host;
    }
    case "host_delete": {
      const id = String(args?.id ?? "");
      state.hosts = state.hosts.filter((host) => host.id !== id);
      return null;
    }
    case "keys_list":
      return state.keys;
    case "tunnel_list":
      return [];
    case "tunnel_start":
      throw {
        code: "session",
        message: "Tunnel butuh sesi SSH. Dev bridge tidak punya sesi sungguhan.",
      };
    case "tunnel_stop":
      return null;
    case "key_generate": {
      const input = args?.input as KeyGenerateInput;
      const key: KeyDto = {
        id: nextId("k"),
        label: input.label,
        algorithm: "ssh-ed25519",
        publicKey:
          "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGWa1qUEtDtmSdpIcOU+qEYZg05kXpO4aWC2DL29LDMU",
        fingerprint: "SHA256:5XmUMrvqw8XpDefWGMqu6tw8Drqd8YcYtdbo2k4odgo",
        hasPassphrase: false,
        createdAt: Date.now(),
      };
      state.keys = [...state.keys, key];
      return key;
    }
    case "key_import": {
      const input = args?.input as KeyImportInput;
      if (!input.privateKey.trim()) {
        throw { code: "bad_input", message: "kunci kosong" };
      }
      const key: KeyDto = {
        id: nextId("k"),
        label: input.label,
        algorithm: "ssh-ed25519",
        publicKey:
          "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAICWEi1ktmHX9sT3+VbHejbkwnqKjfcE20nUpS0H0pFrS",
        fingerprint: "SHA256:b3Y0Pk1vB0m5Zbq9m2Xr7sJ4c8Qd1nT6uW0yL3hF5kE",
        hasPassphrase: Boolean(input.passphrase),
        createdAt: Date.now(),
      };
      state.keys = [...state.keys, key];
      return key;
    }
    case "key_delete": {
      const id = String(args?.id ?? "");
      if (state.hosts.some((host) => host.keyId === id)) {
        throw { code: "key_in_use", message: "kunci masih dipakai host" };
      }
      state.keys = state.keys.filter((key) => key.id !== id);
      return null;
    }
    default:
      throw { code: "unsupported", message: `perintah ${command} belum ada di dev bridge` };
  }
}