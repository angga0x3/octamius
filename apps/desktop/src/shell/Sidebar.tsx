import { Plus, LockSimple, ShieldCheck } from "@phosphor-icons/react";

import { useStore, type View } from "../store";

const NAV: Array<{ view: View; index: string; label: string; milestone?: string }> = [
  { view: "hosts", index: "01", label: "Host" },
  { view: "keychain", index: "02", label: "Keychain" },
  { view: "tunnels", index: "03", label: "Tunnel" },
  { view: "snippets", index: "04", label: "Snippet", milestone: "M3" },
  { view: "settings", index: "05", label: "Pengaturan" },
];

export function Sidebar() {
  const hosts = useStore((state) => state.hosts);
  const groups = useStore((state) => state.groups);
  const keys = useStore((state) => state.keys);
  const tunnels = useStore((state) => state.tunnels);
  const view = useStore((state) => state.view);
  const lineFilter = useStore((state) => state.lineFilter);
  const tabs = useStore((state) => state.tabs);
  const activeTabId = useStore((state) => state.activeTabId);
  const setView = useStore((state) => state.setView);
  const setLineFilter = useStore((state) => state.setLineFilter);
  const activateTab = useStore((state) => state.activateTab);
  const setLineForm = useStore((state) => state.setLineForm);
  const toast = useStore((state) => state.toast);
  const lock = useStore((state) => state.lock);

  const sessions = tabs.filter((tab) => tab.kind !== "home");
  const shells = useStore((state) => state.shells);
  const openLocalTab = useStore((state) => state.openLocalTab);

  return (
    <aside className="side">
      <nav className="sec" aria-label="Modul">
        {NAV.map((item) => (
          <button
            key={item.view}
            className="nav"
            aria-current={view === item.view ? "page" : undefined}
            disabled={Boolean(item.milestone)}
            title={
              item.milestone ? `${item.label} menyusul di ${item.milestone}` : undefined
            }
            onClick={() => {
              if (item.milestone) {
                toast("info", `${item.label} menyusul di ${item.milestone}.`);
                return;
              }
              setView(item.view);
            }}
          >
            <span className="idx">{item.index}</span>
            {item.label}
            <span className="cnt">
              {item.view === "hosts"
                ? hosts.length
                : item.view === "keychain"
                  ? keys.length
                  : item.view === "tunnels"
                    ? tunnels.length
                    : (item.milestone ?? "")}
            </span>
          </button>
        ))}
      </nav>

      <div className="sec">
        <div className="lbl">
          Line
          <button
            className="ib sm"
            aria-label="Line baru"
            title="Line baru"
            onClick={() => setLineForm(true)}
          >
            <Plus size={13} aria-hidden="true" />
          </button>
        </div>
        <button
          className="nav"
          aria-current={view === "hosts" && lineFilter === null ? "page" : undefined}
          onClick={() => {
            setView("hosts");
            setLineFilter(null);
          }}
        >
          <span className="bar" style={{ ["--c" as string]: "var(--bone-3)" }} aria-hidden="true" />
          <span className="nm">Semua host</span>
          <span className="cnt">{hosts.length}</span>
        </button>
        {groups.map((group) => (
          <button
            key={group.id}
            className="nav"
            aria-current={view === "hosts" && lineFilter === group.id ? "page" : undefined}
            onClick={() => {
              setView("hosts");
              setLineFilter(group.id);
            }}
          >
            <span
              className="bar"
              style={{ ["--c" as string]: group.color }}
              aria-hidden="true"
            />
            <span className="nm">{group.name}</span>
            <span className="cnt">
              {group.code} · {hosts.filter((host) => host.groupId === group.id).length}
            </span>
          </button>
        ))}
      </div>

      <div className="sec">
        <div className="lbl">
          Sesi aktif
          <span className="mono" style={{ letterSpacing: 0 }}>
            {sessions.length || ""}
          </span>
        </div>
        {sessions.length === 0 ? (
          <div className="empty-s">
            Belum ada sesi. Pilih host, lalu buka rencana koneksi untuk menyambung.
          </div>
        ) : (
          sessions.map((tab) => (
            <button
              key={tab.id}
              className="nav"
              aria-current={activeTabId === tab.id ? "page" : undefined}
              onClick={() => activateTab(tab.id)}
            >
              <span
                className={`dot ${tab.status === "online" ? "live" : ""}`}
                style={{
                  ["--c" as string]:
                    tab.status === "closed" || tab.status === "error"
                      ? "var(--flare)"
                      : tab.status === "connecting"
                        ? "var(--amber)"
                        : tab.color,
                }}
                aria-hidden="true"
              />
              <span className="nm">{tab.title}</span>
              <span className="cnt">
                {tab.kind === "plan" ? "rencana" : tab.status === "online" ? "aktif" : tab.status}
              </span>
            </button>
          ))
        )}
      </div>

      <div className="sec">
        <div className="lbl">Terminal lokal</div>
        {shells.length === 0 ? (
          <div className="empty-s">Tidak ada shell terdeteksi.</div>
        ) : (
          shells.slice(0, 5).map((profile) => (
            <button
              key={profile.id}
              className="nav"
              onClick={() => openLocalTab(profile)}
              title={profile.program}
            >
              <span className="bar" style={{ ["--c" as string]: "var(--cyan)" }} aria-hidden="true" />
              <span className="nm">{profile.label}</span>
            </button>
          ))
        )}
      </div>

      <div className="vault">
        <div className="vrow">
          <ShieldCheck size={15} aria-hidden="true" style={{ color: "var(--acc)" }} />
          <span className="lbl" style={{ color: "var(--acc)" }}>
            Vault terbuka
          </span>
          <button
            className="ib sm"
            style={{ marginLeft: "auto" }}
            title="Kunci vault (Ctrl Shift L)"
            aria-label="Kunci vault"
            onClick={() => void lock()}
          >
            <LockSimple size={14} aria-hidden="true" />
          </button>
        </div>
        <div className="vsub">Argon2id · XChaCha20-Poly1305</div>
      </div>
    </aside>
  );
}