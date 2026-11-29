import { useState } from "react";

import { Modal } from "../../components/Modal";
import { keyImportError } from "../../lib/keyErrors";
import { useStore } from "../../store";

export type KeyFormMode = "generate" | "import";

export function KeyForm({ mode, onClose }: { mode: KeyFormMode; onClose: () => void }) {
  const generateKey = useStore((state) => state.generateKey);
  const importKey = useStore((state) => state.importKey);

  const [label, setLabel] = useState("");
  const [body, setBody] = useState("");
  const [passphrase, setPassphrase] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [fileName, setFileName] = useState("");

  const submit = async (event?: { preventDefault: () => void }) => {
    event?.preventDefault();
    if (busy) return;
    if (label.trim().length === 0) {
      setError("Label kunci wajib diisi.");
      return;
    }
    if (mode === "import" && body.trim().length === 0) {
      setError("Tempel isi kunci atau pilih berkasnya.");
      return;
    }

    setBusy(true);
    setError("");
    try {
      if (mode === "generate") {
        await generateKey(label.trim());
      } else {
        await importKey({
          label: label.trim(),
          privateKey: body,
          passphrase: passphrase.length > 0 ? passphrase : null,
        });
      }
      onClose();
    } catch (failure) {
      setError(keyImportError(failure));
    } finally {
      setBusy(false);
    }
  };

  const readFile = async (file: File | undefined) => {
    if (!file) return;
    try {
      const text = await file.text();
      setBody(text);
      setFileName(file.name);
      setError("");
      if (label.trim().length === 0) {
        setLabel(file.name.replace(/\.(pem|key|ppk|txt)$/i, ""));
      }
    } catch {
      setError("Berkas tidak bisa dibaca.");
    }
  };

  return (
    <Modal
      label="Keychain"
      title={mode === "generate" ? "Kunci baru" : "Impor kunci"}
      description={
        mode === "generate"
          ? "Dibuat sebagai Ed25519 di perangkat ini. Isi privat langsung disegel ke vault; tidak ada salinan di disk."
          : "OpenSSH (termasuk yang berpassphrase) atau PuTTY PPK. Passphrase dipakai sekali saat impor, lalu isinya disegel tanpa proteksi berkas."
      }
      width={560}
      onClose={onClose}
      footer={
        <>
          <button className="btn ghost" onClick={onClose}>
            Batal
          </button>
          <button className="btn pri" type="button" onClick={() => void submit()} disabled={busy}>
            {busy ? "Memproses..." : mode === "generate" ? "Buat kunci" : "Impor"}
          </button>
        </>
      }
    >
      <form onSubmit={(event) => void submit(event)} style={{ display: "contents" }}>
        <div className="field">
          <label className="lbl" htmlFor="k-label">
            Label
          </label>
          <input
            id="k-label"
            className="inp"
            value={label}
            onChange={(event) => setLabel(event.target.value)}
            placeholder={mode === "generate" ? "deploy-ed25519" : "kunci-dari-laptop-lama"}
            data-autofocus
          />
        </div>

        {mode === "import" ? (
          <>
            <div className="field">
              <label className="lbl" htmlFor="k-body">
                Isi kunci privat
              </label>
              <textarea
                id="k-body"
                className="inp mono"
                rows={7}
                value={body}
                onChange={(event) => setBody(event.target.value)}
                placeholder="-----BEGIN OPENSSH PRIVATE KEY-----"
                spellCheck={false}
              />
              <div className="khint">
                <label className="btn ghost sm filebtn">
                  Pilih berkas
                  <input
                    type="file"
                    accept=".pem,.key,.ppk,.txt,text/plain"
                    onChange={(event) => void readFile(event.target.files?.[0])}
                  />
                </label>
                <span className="kfilename mono">{fileName || "belum ada berkas"}</span>
              </div>
            </div>

            <div className="field">
              <label className="lbl" htmlFor="k-pass">
                Passphrase (opsional)
              </label>
              <input
                id="k-pass"
                className="inp"
                type="password"
                value={passphrase}
                onChange={(event) => setPassphrase(event.target.value)}
                autoComplete="new-password"
                placeholder="kosongkan jika kunci tidak terkunci"
              />
            </div>
          </>
        ) : (
          <p className="note">
            Kunci Ed25519 tidak punya passphrase tersendiri. Yang menjaganya adalah vault: kunci
            hilang dari memori begitu vault dikunci.
          </p>
        )}

        <div style={{ minHeight: 18, color: "var(--flare)", fontSize: 12 }} role="alert">
          {error}
        </div>
      </form>
    </Modal>
  );
}