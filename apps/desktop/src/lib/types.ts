export type AuthMethod = "password" | "key" | "agent" | "keyboard_interactive" | "prompt";

export interface HostDto {
  id: string;
  groupId: string | null;
  label: string;
  hostname: string;
  port: number;
  username: string | null;
  authMethod: AuthMethod;
  keyId: string | null;
  tags: string[];
  jumpHostIds: string[];
  lastConnectedAt: number | null;
}

export interface GroupDto {
  id: string;
  parentId: string | null;
  name: string;
  code: string;
  color: string;
  sortOrder: number;
}

export interface HostInput {
  id?: string;
  groupId: string | null;
  label: string;
  hostname: string;
  port: number;
  username: string | null;
  authMethod: AuthMethod;
  keyId: string | null;
  tags: string[];
  jumpHostIds: string[];
}

export interface GroupInput {
  name: string;
  code: string;
  color: string;
}

export interface KeyDto {
  id: string;
  label: string;
  algorithm: string;
  publicKey: string;
  fingerprint: string;
  hasPassphrase: boolean;
  createdAt: number;
}

export interface KeyGenerateInput {
  label: string;
}

export interface KeyImportInput {
  label: string;
  privateKey: string;
  passphrase?: string | null;
}

export type TunnelKind = "local" | "dynamic";

export interface TunnelDto {
  id: string;
  sessionId: string;
  kind: TunnelKind;
  bindAddress: string;
  /** Absent for a SOCKS tunnel: the client names the target per connection. */
  targetHost: string | null;
  targetPort: number | null;
  accepted: number;
}

export interface TunnelInput {
  sessionId: string;
  kind: TunnelKind;
  targetHost?: string | null;
  targetPort?: number | null;
  bindHost?: string | null;
  bindPort?: number | null;
}

export interface VaultStatus {
  initialised: boolean;
  unlocked: boolean;
}

export interface CreatedVault {
  recoveryPhrase: string;
}

/** What the server presented during key exchange. `publicKey` is the OpenSSH
 * one-line form, so it can be written to known_hosts verbatim. */
export interface HostKeyInfo {
  keyType: string;
  sha256: string;
  publicKey: string;
}

export const AUTH_LABEL: Record<AuthMethod, string> = {
  password: "Password",
  key: "SSH key",
  agent: "Agent",
  keyboard_interactive: "2FA / OTP",
  prompt: "Tanya saat konek",
};

export function isOnline(host: HostDto): boolean {
  const last = host.lastConnectedAt;
  return last !== null && Date.now() - last < 1000 * 60 * 60 * 24;
}