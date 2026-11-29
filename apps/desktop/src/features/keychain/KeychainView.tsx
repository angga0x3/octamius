import { useState } from "react";
import { Key, Copy, Trash, Plus, UploadSimple } from "@phosphor-icons/react";

import type { KeyDto } from "../../lib/types";
import { useStore } from "../../store";
import { KeyForm, type KeyFormMode } from "./KeyForm";

function shortAlgorithm(algorithm: string): string {
  if (algorithm === "ssh-ed25519") return "ed25519";
  if (algorithm === "ssh-rsa") return "rsa";
  if (algorithm.startsWith("ecdsa-")) return "ecdsa";
  return algorithm;
}

async function copyText(text: string): Promise<void> {
  if (navigator.clipboard?.writeText) {
    await navigator.clipboard.writeText(text);
    return;
  }
  // Older webviews expose no async clipboard; the textarea trick still works
  // there and is the difference between a working button and a dead one.
  const area = document.createElement("textarea");
  area.value = text;
  area.setAttribute("readonly", "");
  area.style.position = "fixed";
  area.style.opacity = "0";
  document.body.appendChild(area);
  area.select();
  const copied = document.execCommand("copy");
  area.remove();
  if (!copied) throw new Error("clipboard ditolak");
}

export function KeychainView() {
  const keys = useStore((state) => state.keys);
  const hosts = useStore((state) => state.hosts);
  const deleteKey = useStore((state) => state.deleteKey);
  const toast = useStore((state) => state.toast);
  const [form, setForm] = useState<KeyFormMode | null>(null);

  const usage = (id: string) => hosts.filter((host) => host.keyId === id).length;
  const ed25519 = keys.filter((key) => key.algorithm === "ssh-ed25519").length;
  const protectedKeys = keys.filter((key) => key.hasPassphrase).length;

  const copy = async (key: KeyDto) => {
    try {
      await copyText(key.publicKey);
      toast("ok", `Public key ${key.label} disalin.`);
    } catch {
      toast("warn", "Clipboard menolak. Blokir teks kuncinya secara manual.");
    }
  };

  const remove = async (key: KeyDto) => {
    const used = usage(key.id);
    if (used > 0) {
      toast("warn", `${key.label} dipakai ${used} host. Pindahkan host itu dulu.`);
      return;
    }
    await deleteKey(key.id);
  };

  return (
    <div className="view">
      <div className="vhead">
        <div className="vtop">
          <span className="lbl">02 · Keychain</span>
          <span className="sp" />
          <button className="btn ghost" onClick={() => setForm("import")}>
            <UploadSimple size={14} aria-hidden="true" />
            Impor kunci
          </button>
          <button className="btn pri" onClick={() => setForm("generate")}>
            <Plus size={14} aria-hidden="true" />
            Buat kunci
          </button>
        </div>

        <h1 className="vtitle">
          Kunci <em>SSH</em>
          <sup>{keys.length}</sup>
        </h1>

        <div className="meta">
          <span>
            <b>{ed25519}</b> ed25519
          </span>
          <span>
            <b>{keys.length - ed25519}</b> algoritma lain
          </span>
          <span>
            <b>{protectedKeys}</b> datang dengan passphrase
          </span>
          <span>
            <b>{hosts.filter((host) => host.keyId !== null).length}</b> host memakai kunci
          </span>
        </div>
      </div>

      <div className="vbody">
        {keys.length === 0 ? (
          <div className="empty">
            <div className="serif">Keychain kosong.</div>
            <p>
              Buat kunci Ed25519 di perangkat ini, atau impor kunci OpenSSH dan PuTTY yang sudah
              ada. Isi privat disegel dengan kunci vault, bukan disimpan apa adanya.
            </p>
            <div style={{ display: "flex", gap: 10, justifyContent: "center", marginTop: 18 }}>
              <button className="btn" onClick={() => setForm("generate")}>
                <Plus size={14} aria-hidden="true" />
                Buat kunci
              </button>
              <button className="btn ghost" onClick={() => setForm("import")}>
                <UploadSimple size={14} aria-hidden="true" />
                Impor kunci
              </button>
            </div>
          </div>
        ) : (
          <ul className="keylist">
            {keys.map((key) => {
              const used = usage(key.id);
              return (
                <li className="krow" key={key.id}>
                  <Key size={18} aria-hidden="true" className="kicon" />
                  <div className="kmain">
                    <div className="khead">
                      <span className="kname">{key.label}</span>
                      <span className="kchip mono">{shortAlgorithm(key.algorithm)}</span>
                      {key.hasPassphrase ? <span className="kchip dim">passphrase</span> : null}
                      <span className="kuse">
                        {used === 0 ? "belum dipakai" : `${used} host`}
                      </span>
                    </div>
                    <div className="kfp mono">{key.fingerprint}</div>
                    <div className="kpub mono" title={key.publicKey}>
                      {key.publicKey}
                    </div>
                  </div>
                  <div className="kact">
                    <button
                      className="ib"
                      onClick={() => void copy(key)}
                      aria-label={`Salin public key ${key.label}`}
                      title="Salin public key"
                    >
                      <Copy size={14} aria-hidden="true" />
                    </button>
                    <button
                      className="ib"
                      onClick={() => void remove(key)}
                      aria-label={`Hapus kunci ${key.label}`}
                      title={used > 0 ? `Dipakai ${used} host` : "Hapus kunci"}
                      disabled={used > 0}
                    >
                      <Trash size={14} aria-hidden="true" />
                    </button>
                  </div>
                </li>
              );
            })}
          </ul>
        )}
      </div>

      {form ? <KeyForm mode={form} onClose={() => setForm(null)} /> : null}
    </div>
  );
}
