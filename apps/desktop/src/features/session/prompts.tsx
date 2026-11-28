import { useState } from "react";
import { create } from "zustand";

import { Modal } from "../../components/Modal";
import type { HostKeyInfo } from "../../lib/types";

interface PasswordRequest {
  kind: "password";
  host: string;
  resolve: (value: string | null) => void;
}

interface HostKeyRequest {
  kind: "hostkey";
  host: string;
  port: number;
  key: HostKeyInfo;
  resolve: (value: boolean) => void;
}

type Request = PasswordRequest | HostKeyRequest;

interface PromptState {
  request: Request | null;
  set: (request: Request | null) => void;
}

export const usePrompts = create<PromptState>()((set) => ({
  request: null,
  set: (request) => set({ request }),
}));

export function askPassword(host: string): Promise<string | null> {
  return new Promise((resolve) => {
    usePrompts.getState().set({ kind: "password", host, resolve });
  });
}

export function askHostKey(host: string, port: number, key: HostKeyInfo): Promise<boolean> {
  return new Promise((resolve) => {
    usePrompts.getState().set({ kind: "hostkey", host, port, key, resolve });
  });
}

function answer(request: Request, value: string | boolean | null): void {
  usePrompts.getState().set(null);
  if (request.kind === "password") request.resolve(value as string | null);
  else request.resolve(Boolean(value));
}

function PasswordDialog({ request }: { request: PasswordRequest }) {
  const [password, setPassword] = useState("");

  return (
    <Modal
      label="Autentikasi"
      title="Password diperlukan"
      description={`Server ${request.host} meminta password. Nilai ini dipakai untuk percobaan ini saja dan tidak disimpan.`}
      width={460}
      accent="var(--cyan)"
      onClose={() => answer(request, null)}
      footer={
        <>
          <button className="btn ghost" onClick={() => answer(request, null)}>
            Batal
          </button>
          <button
            className="btn pri"
            type="button"
            disabled={password.length === 0}
            onClick={() => answer(request, password)}
          >
            Sambungkan
          </button>
        </>
      }
    >
      <div className="field">
        <label className="lbl" htmlFor="session-password">
          Password
        </label>
        <input
          id="session-password"
          className="inp"
          type="password"
          autoComplete="off"
          value={password}
          onChange={(event) => setPassword(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter" && password.length > 0) answer(request, password);
          }}
          data-autofocus
        />
      </div>
      <div className="note">
        Password tidak ditulis ke log, tidak masuk clipboard, dan tidak dikirim ke mana pun selain
        server tujuan.
      </div>
    </Modal>
  );
}

function groups(fingerprint: string): string[] {
  const body = fingerprint.replace(/^SHA256:/, "");
  return body.match(/.{1,4}/g) ?? [body];
}

function HostKeyDialog({ request }: { request: HostKeyRequest }) {
  return (
    <Modal
      label="Verifikasi host key"
      title="Host belum dikenal"
      description={
        <>
          Keaslian <b className="mono">{request.host}</b> belum bisa diverifikasi. Bandingkan
          fingerprint di bawah dengan yang diberikan administrator server.
        </>
      }
      width={560}
      accent="var(--amber)"
      onClose={() => answer(request, false)}
      footer={
        <>
          <button className="btn ghost" onClick={() => answer(request, false)}>
            Tolak
          </button>
          <button className="btn pri" type="button" onClick={() => answer(request, true)}>
            Percaya dan simpan
          </button>
        </>
      }
    >
      <div className="field">
        <span className="lbl">Algoritma</span>
        <span className="mono">{request.key.keyType}</span>
      </div>
      <div className="field">
        <span className="lbl">Fingerprint SHA256</span>
        <div
          className="mono"
          style={{
            display: "grid",
            gridTemplateColumns: "repeat(6, 1fr)",
            gap: 4,
            fontSize: 12,
            color: "var(--amber)",
          }}
        >
          {groups(request.key.sha256).map((group, index) => (
            <span
              key={`${group}-${index}`}
              style={{
                padding: "5px 0",
                textAlign: "center",
                background: "var(--ink-0)",
                border: "1px solid var(--line-2)",
                borderRadius: 5,
              }}
            >
              {group}
            </span>
          ))}
        </div>
      </div>
      <div className="note">
        Key ini disimpan ke known_hosts. Jika nanti berubah, koneksi akan diblokir sampai Anda
        memeriksanya.
      </div>
    </Modal>
  );
}

export function PromptLayer() {
  const request = usePrompts((state) => state.request);
  if (!request) return null;
  return request.kind === "password" ? (
    <PasswordDialog request={request} />
  ) : (
    <HostKeyDialog request={request} />
  );
}