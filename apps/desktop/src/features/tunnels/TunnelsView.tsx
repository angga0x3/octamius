import { useEffect, useState } from "react";
import { ArrowsLeftRight, Plugs, PlugsConnected, Trash } from "@phosphor-icons/react";

import { IpcError } from "../../lib/ipc";
import type { TunnelKind } from "../../lib/types";
import { useStore } from "../../store";

function message(error: unknown): string {
  if (error instanceof IpcError) {
    if (error.code === "bind_public_unsupported") {
      return "Hanya 127.0.0.1 yang bisa dipakai sebagai alamat bind saat ini.";
    }
    if (error.code === "session") return "Sesi sudah berakhir. Sambungkan ulang host-nya.";
    return error.message;
  }
  if (error instanceof Error) return error.message;
  return "operasi gagal";
}

/** Counts only move while someone uses the tunnel, so a slow poll is enough and
 * costs one command, not one connection. */
const POLL_MS = 3000;

export function TunnelsView() {
  const tunnels = useStore((state) => state.tunnels);
  const tabs = useStore((state) => state.tabs);
  const loadTunnels = useStore((state) => state.loadTunnels);
  const startTunnel = useStore((state) => state.startTunnel);
  const stopTunnel = useStore((state) => state.stopTunnel);
  const toast = useStore((state) => state.toast);

  const sessions = tabs.filter((tab) => tab.kind === "session" && tab.sessionKind === "ssh");
  const [kind, setKind] = useState<TunnelKind>("local");
  const [sessionId, setSessionId] = useState("");
  const [targetHost, setTargetHost] = useState("");
  const [targetPort, setTargetPort] = useState("");
  const [bindPort, setBindPort] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    void loadTunnels();
    const timer = window.setInterval(() => void loadTunnels(), POLL_MS);
    return () => window.clearInterval(timer);
  }, [loadTunnels]);

  useEffect(() => {
    if (!sessions.some((tab) => tab.id === sessionId)) {
      setSessionId(sessions[0]?.id ?? "");
    }
  }, [sessions, sessionId]);

  const submit = async (event?: { preventDefault: () => void }) => {
    event?.preventDefault();
    if (busy) return;
    if (!sessionId) {
      setError("Pilih sesi SSH yang aktif lebih dulu.");
      return;
    }
    const port = Number(targetPort);
    if (kind === "local") {
      if (targetHost.trim().length === 0) {
        setError("Host tujuan wajib diisi.");
        return;
      }
      if (!Number.isInteger(port) || port < 1 || port > 65535) {
        setError("Port tujuan harus 1 sampai 65535.");
        return;
      }
    }
    if (bindPort.trim().length > 0) {
      const local = Number(bindPort);
      if (!Number.isInteger(local) || local < 1 || local > 65535) {
        setError("Port lokal harus 1 sampai 65535, atau kosongkan.");
        return;
      }
    }

    setBusy(true);
    setError("");
    try {
      await startTunnel({
        sessionId,
        kind,
        targetHost: kind === "local" ? targetHost.trim() : null,
        targetPort: kind === "local" ? port : null,
        bindHost: "127.0.0.1",
        bindPort: bindPort.trim().length > 0 ? Number(bindPort) : null,
      });
      setTargetHost("");
      setTargetPort("");
      setBindPort("");
    } catch (failure) {
      setError(message(failure));
      toast("err", message(failure));
    } finally {
      setBusy(false);
    }
  };

  const title = (id: string) =>
    tabs.find((tab) => tab.id === id)?.title ?? "sesi berakhir";

  return (
    <div className="view">
      <div className="vhead">
        <div className="vtop">
          <span className="lbl">03 · Tunnel</span>
          <span className="sp" />
        </div>

        <h1 className="vtitle">
          Tunnel <em>lokal</em>
          <sup>{tunnels.length}</sup>
        </h1>

        <div className="meta">
          <span>
            <b>{sessions.length}</b> sesi SSH siap
          </span>
          <span>
            <b>{tunnels.reduce((total, tunnel) => total + tunnel.accepted, 0)}</b> koneksi lewat
            tunnel
          </span>
          <span>bind hanya 127.0.0.1</span>
        </div>
      </div>

      <div className="vbody">
        {sessions.length === 0 ? (
          <div className="empty">
            <div className="serif">Belum ada sesi SSH.</div>
            <p>
              Tunnel menumpang koneksi yang sudah terautentikasi. Buka sebuah host, sambungkan,
              lalu kembali ke sini untuk meneruskan port.
            </p>
          </div>
        ) : (
          <form className="tform" onSubmit={(event) => void submit(event)}>
            <div className="field">
              <span className="lbl">Jenis</span>
              <div className="seg full" role="group" aria-label="Jenis tunnel">
                <button
                  type="button"
                  aria-pressed={kind === "local"}
                  className={kind === "local" ? "on" : ""}
                  onClick={() => setKind("local")}
                >
                  Port lokal
                </button>
                <button
                  type="button"
                  aria-pressed={kind === "dynamic"}
                  className={kind === "dynamic" ? "on" : ""}
                  onClick={() => setKind("dynamic")}
                >
                  SOCKS5
                </button>
              </div>
            </div>
            <div className="field">
              <label className="lbl" htmlFor="t-session">
                Sesi
              </label>
              <select
                id="t-session"
                className="inp"
                value={sessionId}
                onChange={(event) => setSessionId(event.target.value)}
              >
                {sessions.map((tab) => (
                  <option key={tab.id} value={tab.id}>
                    {tab.title}
                  </option>
                ))}
              </select>
            </div>
            {kind === "local" ? (
              <>
                <div className="field">
                  <label className="lbl" htmlFor="t-host">
                    Host tujuan
                  </label>
                  <input
                    id="t-host"
                    className="inp mono"
                    value={targetHost}
                    onChange={(event) => setTargetHost(event.target.value)}
                    placeholder="127.0.0.1"
                    spellCheck={false}
                    autoComplete="off"
                  />
                </div>
                <div className="field">
                  <label className="lbl" htmlFor="t-port">
                    Port tujuan
                  </label>
                  <input
                    id="t-port"
                    className="inp mono"
                    value={targetPort}
                    onChange={(event) => setTargetPort(event.target.value)}
                    placeholder="5432"
                    inputMode="numeric"
                  />
                </div>
              </>
            ) : null}
            <div className="field">
              <label className="lbl" htmlFor="t-bind">
                Port lokal
              </label>
              <input
                id="t-bind"
                className="inp mono"
                value={bindPort}
                onChange={(event) => setBindPort(event.target.value)}
                placeholder="otomatis"
                inputMode="numeric"
              />
            </div>
            <button className="btn pri" type="submit" disabled={busy}>
              <Plugs size={14} aria-hidden="true" />
              {busy ? "Membuka..." : "Mulai"}
            </button>
            <div className="terr" role="alert">
              {error}
            </div>
          </form>
        )}

        {tunnels.length === 0 ? (
          sessions.length === 0 ? null : (
            <div className="empty-s" style={{ padding: "26px 2px" }}>
              Belum ada tunnel aktif. Port lokal dipilih sistem kalau dikosongkan.
            </div>
          )
        ) : (
          <ul className="tlist">
            {tunnels.map((tunnel) => (
              <li className="trow" key={tunnel.id}>
                <PlugsConnected size={18} aria-hidden="true" className="ticon" />
                <div className="tmain">
                  <div className="thead">
                    <span className="tbind mono">{tunnel.bindAddress}</span>
                    <ArrowsLeftRight size={13} aria-hidden="true" className="tarrow" />
                    <span className="ttarget mono">
                      {tunnel.kind === "dynamic"
                        ? "SOCKS5"
                        : `${tunnel.targetHost}:${tunnel.targetPort}`}
                    </span>
                  </div>
                  <div className="tsub">
                    {title(tunnel.sessionId)} · {tunnel.accepted} koneksi
                  </div>
                </div>
                <button
                  className="ib"
                  onClick={() => void stopTunnel(tunnel.id)}
                  aria-label={`Hentikan tunnel ${tunnel.bindAddress}`}
                  title="Hentikan"
                >
                  <Trash size={14} aria-hidden="true" />
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>
    </div>
  );
}