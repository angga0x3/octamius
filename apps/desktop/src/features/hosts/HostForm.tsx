import { useState } from "react";

import { Modal } from "../../components/Modal";
import { parseTarget } from "../../lib/format";
import type { AuthMethod, HostInput } from "../../lib/types";
import { useStore } from "../../store";

const AUTH_CHOICES: Array<{ value: AuthMethod; label: string; disabled?: boolean; hint?: string }> = [
  { value: "agent", label: "Agent" },
  { value: "password", label: "Password" },
  { value: "keyboard_interactive", label: "2FA / OTP" },
  { value: "prompt", label: "Tanya saat konek" },
  { value: "key", label: "SSH key" },
];

export function HostForm() {
  const form = useStore((state) => state.hostForm);
  const hosts = useStore((state) => state.hosts);
  const groups = useStore((state) => state.groups);
  const keys = useStore((state) => state.keys);
  const saveHost = useStore((state) => state.saveHost);
  const closeHostForm = useStore((state) => state.closeHostForm);

  const editing = form.hostId ? hosts.find((host) => host.id === form.hostId) : undefined;
  const prefill = form.prefill ?? {};

  const [label, setLabel] = useState(prefill.label ?? editing?.label ?? "");
  const [hostname, setHostname] = useState(prefill.hostname ?? editing?.hostname ?? "");
  const [port, setPort] = useState(String(prefill.port ?? editing?.port ?? 22));
  const [username, setUsername] = useState(prefill.username ?? editing?.username ?? "");
  const [groupId, setGroupId] = useState<string>(prefill.groupId ?? editing?.groupId ?? groups[0]?.id ?? "");
  const [auth, setAuth] = useState<AuthMethod>(prefill.authMethod ?? editing?.authMethod ?? "agent");
  const [keyId, setKeyId] = useState<string>(prefill.keyId ?? editing?.keyId ?? "");
  const [jump, setJump] = useState<string>(prefill.jumpHostIds?.[0] ?? editing?.jumpHostIds[0] ?? "");
  const [tags, setTags] = useState((prefill.tags ?? editing?.tags ?? []).join(", "));
  const [error, setError] = useState("");

  const submit = (event?: { preventDefault: () => void }) => {
    event?.preventDefault();
    const trimmedHost = hostname.trim();
    if (label.trim().length === 0) return setError("Label wajib diisi.");
    if (trimmedHost.length === 0) return setError("Alamat wajib diisi.");
    const numericPort = Number(port);
    if (!Number.isInteger(numericPort) || numericPort < 1 || numericPort > 65535) {
      return setError("Port harus 1 sampai 65535.");
    }
    if (jump && editing && jump === editing.id) return setError("Host tidak bisa menjadi jump host dirinya sendiri.");
    if (auth === "key" && !keyId) return setError("Pilih kunci dari keychain, atau buat dulu di modul Keychain.");

    const target = parseTarget(trimmedHost);
    if (!target) return setError("Alamat tidak valid.");

    const input: HostInput = {
      id: editing?.id,
      groupId: groupId || null,
      label: label.trim(),
      hostname: target.hostname,
      port: numericPort,
      username: username.trim() || null,
      authMethod: auth,
      keyId: keyId || null,
      tags: tags
        .split(",")
        .map((tag) => tag.trim())
        .filter(Boolean),
      jumpHostIds: jump ? [jump] : [],
    };
    void saveHost(input);
  };

  return (
    <Modal
      label="01 · Host"
      title={editing ? "Edit host" : "Host baru"}
      description={
        editing
          ? undefined
          : "Isi tujuan dan cara autentikasi. Kredensial disimpan terenkripsi di vault."
      }
      width={620}
      onClose={closeHostForm}
      footer={
        <>
          <button className="btn ghost" onClick={closeHostForm}>
            Batal
          </button>
          <button className="btn pri" onClick={() => submit()} type="button">
            Simpan
          </button>
        </>
      }
    >
      <form onSubmit={submit} style={{ display: "contents" }}>
        <div className="grid2">
          <div className="field">
            <label className="lbl" htmlFor="f-label">
              Label
            </label>
            <input
              id="f-label"
              className="inp"
              value={label}
              onChange={(event) => setLabel(event.target.value)}
              placeholder="prod-web-03"
              data-autofocus
            />
          </div>
          <div className="field">
            <label className="lbl" htmlFor="f-group">
              Line
            </label>
            <select
              id="f-group"
              className="inp"
              value={groupId}
              onChange={(event) => setGroupId(event.target.value)}
            >
              <option value="">Tanpa line</option>
              {groups.map((group) => (
                <option key={group.id} value={group.id}>
                  {group.code} · {group.name}
                </option>
              ))}
            </select>
          </div>
        </div>

        <div className="grid-hp">
          <div className="field">
            <label className="lbl" htmlFor="f-host">
              Alamat
            </label>
            <input
              id="f-host"
              className="inp mono"
              value={hostname}
              onChange={(event) => setHostname(event.target.value)}
              placeholder="10.0.0.1 atau server.example.com"
              spellCheck={false}
            />
          </div>
          <div className="field">
            <label className="lbl" htmlFor="f-port">
              Port
            </label>
            <input
              id="f-port"
              className="inp mono"
              type="number"
              min={1}
              max={65535}
              value={port}
              onChange={(event) => setPort(event.target.value)}
            />
          </div>
          <div className="field">
            <label className="lbl" htmlFor="f-user">
              User
            </label>
            <input
              id="f-user"
              className="inp mono"
              value={username}
              onChange={(event) => setUsername(event.target.value)}
              placeholder="root"
              spellCheck={false}
            />
          </div>
        </div>

        <div className="field">
          <span className="lbl">Autentikasi</span>
          <div className="seg full" role="group" aria-label="Metode autentikasi">
            {AUTH_CHOICES.map((choice) => (
              <button
                key={choice.value}
                type="button"
                className={auth === choice.value ? "on" : ""}
                aria-pressed={auth === choice.value}
                disabled={choice.disabled}
                title={choice.hint}
                onClick={() => setAuth(choice.value)}
              >
                {choice.label}
              </button>
            ))}
          </div>
        </div>

        {auth === "key" ? (
          <div className="field">
            <label className="lbl" htmlFor="f-key">
              Kunci
            </label>
            {keys.length === 0 ? (
              <p className="note" style={{ marginTop: 0 }}>
                Keychain kosong. Buat kunci Ed25519 atau impor kunci OpenSSH di modul Keychain,
                lalu kembali ke sini.
              </p>
            ) : (
              <select
                id="f-key"
                className="inp"
                value={keyId}
                onChange={(event) => setKeyId(event.target.value)}
              >
                <option value="">Pilih kunci</option>
                {keys.map((key) => (
                  <option key={key.id} value={key.id}>
                    {key.label} · {key.fingerprint.slice(0, 16)}...
                  </option>
                ))}
              </select>
            )}
          </div>
        ) : null}

        <div className="grid2">
          <div className="field">
            <label className="lbl" htmlFor="f-jump">
              Jump host
            </label>
            <select
              id="f-jump"
              className="inp"
              value={jump}
              onChange={(event) => setJump(event.target.value)}
            >
              <option value="">Langsung</option>
              {hosts
                .filter((host) => host.id !== editing?.id)
                .map((host) => (
                  <option key={host.id} value={host.id}>
                    {host.label}
                  </option>
                ))}
            </select>
          </div>
          <div className="field">
            <label className="lbl" htmlFor="f-tags">
              Tag
            </label>
            <input
              id="f-tags"
              className="inp"
              value={tags}
              onChange={(event) => setTags(event.target.value)}
              placeholder="web, nginx"
            />
          </div>
        </div>

        <div style={{ minHeight: 18, color: "var(--flare)", fontSize: 12 }} role="alert">
          {error}
        </div>
      </form>
    </Modal>
  );
}