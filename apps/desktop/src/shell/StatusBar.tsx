import { ShieldCheck } from "@phosphor-icons/react";

import { BRIDGE, hostById, useStore } from "../store";

export function StatusBar() {
  const hosts = useStore((state) => state.hosts);
  const tabs = useStore((state) => state.tabs);
  const activeTabId = useStore((state) => state.activeTabId);
  const view = useStore((state) => state.view);
  const toast = useStore((state) => state.toast);
  const filesOpen = useStore((state) => state.filesOpen);
  const toggleFiles = useStore((state) => state.toggleFiles);

  const tab = tabs.find((row) => row.id === activeTabId);
  const host = tab?.kind === "plan" ? hostById(hosts, tab.hostId) : undefined;

  let middle = <span className="d">tidak ada sesi aktif</span>;
  if (tab?.kind === "session") {
    middle = (
      <>
        <span>{tab.title}</span>
        <span className="d">
          {tab.sessionKind === "local" ? "terminal lokal · ConPTY" : "SSH · russh"}
        </span>
        <span style={{ color: tab.status === "online" ? "var(--acc)" : "var(--amber)" }}>
          {tab.status}
        </span>
      </>
    );
  } else if (view !== "hosts" && activeTabId === "home") {
    middle = <span className="d">modul {view}</span>;
  } else if (host) {
    middle = (
      <>
        <span>
          {host.username ? `${host.username}@` : ""}
          {host.hostname}:{host.port}
        </span>
        <span className="d">rencana koneksi · engine M1 siap</span>
      </>
    );
  }

  return (
    <footer className="statusbar">
      <span className="st-vault">
        <ShieldCheck size={12} aria-hidden="true" />
        VAULT
      </span>
      {middle}
      <span className="sp" />
      {BRIDGE === "demo" ? (
        <span className="demo-badge" title="UI berjalan di browser tanpa aplikasi desktop">
          DEV BRIDGE · DATA DEMO
        </span>
      ) : null}
      <span>{hosts.length} host</span>
      {tab?.kind === "session" && tab.sessionKind === "ssh" ? (
        <button
          aria-pressed={Boolean(filesOpen[tab.id])}
          style={filesOpen[tab.id] ? { color: "var(--acc)" } : undefined}
          onClick={() => toggleFiles(tab.id)}
          title="Panel berkas SFTP (Ctrl Shift E)"
        >
          berkas
        </button>
      ) : null}
      <button onClick={() => toast("info", "Modul tunnel menyusul di M3.")}>tunnel · M3</button>
      <span>UTF-8</span>
      <span>0.1.0</span>
    </footer>
  );
}