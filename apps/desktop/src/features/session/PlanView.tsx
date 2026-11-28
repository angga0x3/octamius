import { Copy, ShieldWarning, Terminal } from "@phosphor-icons/react";

import { AUTH_LABEL } from "../../lib/types";
import { address, sshCommand } from "../../lib/format";
import { groupOf, hostById, useStore } from "../../store";

export function PlanView({ hostId }: { hostId: string }) {
  const hosts = useStore((state) => state.hosts);
  const groups = useStore((state) => state.groups);
  const toast = useStore((state) => state.toast);
  const openSessionTab = useStore((state) => state.openSessionTab);
  const host = hostById(hosts, hostId);

  if (!host) {
    return (
      <div className="empty" style={{ paddingTop: 120 }}>
        <div className="serif">Host tidak ditemukan.</div>
        <p>Host ini sudah dihapus sementara tab-nya masih terbuka.</p>
      </div>
    );
  }

  const group = groupOf(groups, host);
  const color = group?.color ?? "var(--bone-3)";
  const jumps = host.jumpHostIds
    .map((id) => hosts.find((row) => row.id === id))
    .filter((row): row is NonNullable<typeof row> => Boolean(row));
  const command = sshCommand(host, jumps);

  return (
    <div className="view" style={{ overflow: "auto" }}>
      <div className="vhead">
        <div className="lbl">
          <span className="line-badge" style={{ ["--c" as string]: color }}>
            {group?.code ?? "?"}
          </span>
          Rencana koneksi
        </div>
        <h1 className="vtitle">{host.label}</h1>
        <div className="meta">
          <span>
            <b>{address(host)}</b>
          </span>
          <span>
            autentikasi <b>{AUTH_LABEL[host.authMethod]}</b>
          </span>
          <span>
            rute <b>{jumps.length > 0 ? `via ${jumps.map((jump) => jump.label).join(" → ")}` : "langsung"}</b>
          </span>
        </div>
      </div>

      <div className="vbody">
        <div className="route" style={{ ["--c" as string]: color, gap: 0 }}>
          <span className="rnode on o">
            <span className="n" aria-hidden="true" />
            Anda<small>mesin ini</small>
          </span>
          {jumps.map((jump) => (
            <span key={jump.id} style={{ display: "flex", alignItems: "center" }}>
              <span className="rlink flow" aria-hidden="true" />
              <span className="rnode on">
                <span className="n" aria-hidden="true" />
                {jump.label}
                <small>{jump.hostname}</small>
              </span>
            </span>
          ))}
          <span className="rlink flow" aria-hidden="true" />
          <span className="rnode on cur">
            <span className="n" aria-hidden="true" />
            {host.label}
            <small>
              {host.hostname}:{host.port}
            </small>
          </span>
        </div>

        <div className="isec" style={{ marginTop: 28 }}>
          <div className="lbl">
            Perintah yang setara
            <span className="sp" />
            <button
              className="btn sm"
              onClick={() => {
                void navigator.clipboard
                  .writeText(command)
                  .then(() => toast("info", "Perintah disalin."))
                  .catch(() => toast("warn", "Clipboard tidak tersedia."));
              }}
            >
              <Copy size={13} aria-hidden="true" />
              Salin
            </button>
          </div>
          <pre className="code mono" style={{ marginTop: 10, userSelect: "text" }}>
            <span style={{ color: "var(--acc)" }}>$ </span>
            {command}
          </pre>
        </div>

        <div className="isec">
          <div className="lbl">Yang akan dilakukan</div>
          <div className="dl">
            <span className="k">Transport</span>
            <span className="lead" />
            <span className="v">russh · curve25519-sha256 · chacha20-poly1305</span>
          </div>
          <div className="dl">
            <span className="k">Host key</span>
            <span className="lead" />
            <span className="v" style={{ color: "var(--amber)" }}>
              <ShieldWarning size={11} aria-hidden="true" /> akan diminta persetujuan pada koneksi
              pertama
            </span>
          </div>
          <div className="dl">
            <span className="k">Keep-alive</span>
            <span className="lead" />
            <span className="v">30 detik</span>
          </div>
          <div className="dl">
            <span className="k">Terminal</span>
            <span className="lead" />
            <span className="v">xterm-256color · 120×32</span>
          </div>
        </div>

        <div style={{ display: "flex", alignItems: "center", gap: 8, marginTop: 26 }}>
          <button className="btn pri lg" onClick={() => openSessionTab(host.id)}>
            <Terminal size={16} aria-hidden="true" />
            Sambungkan
          </button>
          <button
            className="btn lg"
            onClick={() => {
              void navigator.clipboard
                .writeText(command)
                .then(() => toast("info", "Perintah disalin."))
                .catch(() => toast("warn", "Clipboard tidak tersedia."));
            }}
          >
            <Copy size={15} aria-hidden="true" />
            Salin perintah
          </button>
          <span className="mono" style={{ marginLeft: "auto", fontSize: 11, color: "var(--bone-3)" }}>
            {AUTH_LABEL[host.authMethod]}
            {host.authMethod === "password" || host.authMethod === "prompt"
              ? " · password ditanyakan saat koneksi"
              : " · menunggu modul keychain (M2)"}
          </span>
        </div>
      </div>
    </div>
  );
}