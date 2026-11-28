import { useState } from "react";
import { Copy, PencilSimple, Trash, ArrowRight, Warning } from "@phosphor-icons/react";

import { Modal } from "../../components/Modal";
import { AUTH_LABEL } from "../../lib/types";
import { address, formatRelative, sshCommand } from "../../lib/format";
import { groupOf, hostById, useStore } from "../../store";

export function Inspector() {
  const hosts = useStore((state) => state.hosts);
  const groups = useStore((state) => state.groups);
  const selectedHostId = useStore((state) => state.selectedHostId);
  const openPlan = useStore((state) => state.openPlan);
  const openHostForm = useStore((state) => state.openHostForm);
  const deleteHost = useStore((state) => state.deleteHost);
  const toast = useStore((state) => state.toast);
  const [confirming, setConfirming] = useState(false);

  const host = hostById(hosts, selectedHostId);
  if (!host) {
    return (
      <aside className="insp">
        <div className="lbl">Inspektor</div>
        <h2 style={{ color: "var(--bone-3)" }}>Pilih sebuah host.</h2>
        <p style={{ marginTop: 12, fontSize: 12.5, lineHeight: 1.6, color: "var(--bone-3)" }}>
          Gunakan <span className="kbd">↑</span> <span className="kbd">↓</span> untuk berpindah
          baris, atau <span className="kbd">Ctrl K</span> untuk melompat langsung.
        </p>
      </aside>
    );
  }

  const group = groupOf(groups, host);
  const color = group?.color ?? "var(--bone-3)";
  const jumps = host.jumpHostIds
    .map((id) => hosts.find((row) => row.id === id))
    .filter((row): row is NonNullable<typeof row> => Boolean(row));

  const copyCommand = () => {
    void navigator.clipboard
      .writeText(sshCommand(host, jumps))
      .then(() => toast("info", "Perintah ssh disalin."))
      .catch(() => toast("warn", "Clipboard tidak tersedia."));
  };

  return (
    <aside className="insp">
      <div className="lbl">
        <span className="line-badge" style={{ ["--c" as string]: color }}>
          {group?.code ?? "?"}
        </span>
        {group?.name ?? "tanpa line"}
      </div>

      <h2>{host.label}</h2>
      <button className="addrc" onClick={copyCommand} title="Salin perintah ssh">
        {address(host)}
        <Copy size={12} aria-hidden="true" />
      </button>

      <div className="isec">
        <div className="lbl">Rute</div>
        <div className="route-v" style={{ ["--c" as string]: color }}>
          <div className="stn o">
            <span className="node" aria-hidden="true" />
            <div>
              <div className="t">Anda</div>
              <small>mesin ini · Windows</small>
            </div>
          </div>
          {jumps.map((jump) => (
            <div className="stn" key={jump.id}>
              <span className="node" aria-hidden="true" />
              <div>
                <div className="t">{jump.label}</div>
                <small>
                  {jump.hostname}:{jump.port} · {AUTH_LABEL[jump.authMethod]}
                </small>
              </div>
            </div>
          ))}
          <div className="stn end">
            <span className="node" aria-hidden="true" />
            <div>
              <div className="t">{host.label}</div>
              <small>
                {host.hostname}:{host.port} · {AUTH_LABEL[host.authMethod]}
              </small>
            </div>
          </div>
        </div>
      </div>

      <div className="isec">
        <div className="lbl">Detail</div>
        <div className="dl">
          <span className="k">Autentikasi</span>
          <span className="lead" />
          <span className="v">{AUTH_LABEL[host.authMethod]}</span>
        </div>
        <div className="dl">
          <span className="k">Host key</span>
          <span className="lead" />
          <span className="v" style={{ color: "var(--amber)" }}>
            <Warning size={11} aria-hidden="true" /> belum diperiksa
          </span>
        </div>
        <div className="dl">
          <span className="k">Port</span>
          <span className="lead" />
          <span className="v">{host.port}</span>
        </div>
        <div className="dl">
          <span className="k">Terakhir</span>
          <span className="lead" />
          <span className="v">{formatRelative(host.lastConnectedAt)}</span>
        </div>
        {host.tags.length > 0 ? (
          <div className="dl">
            <span className="k">Tag</span>
            <span className="lead" />
            <span className="v">{host.tags.join(", ")}</span>
          </div>
        ) : null}
      </div>

      <div className="iact">
        <button
          className="btn pri lg"
          style={{ justifyContent: "space-between" }}
          onClick={() => openPlan(host.id)}
        >
          <span style={{ display: "flex", alignItems: "center", gap: 8 }}>
            <ArrowRight size={15} aria-hidden="true" />
            Rencana koneksi
          </span>
          <span className="kbd">Enter</span>
        </button>
        <div className="row">
          <button className="btn" onClick={copyCommand}>
            <Copy size={14} aria-hidden="true" />
            Perintah ssh
          </button>
          <button className="btn" onClick={() => openHostForm(host.id)}>
            <PencilSimple size={14} aria-hidden="true" />
            Edit
          </button>
          <button
            className="btn"
            style={{ flex: "0 0 auto" }}
            aria-label="Hapus host"
            title="Hapus host"
            onClick={() => setConfirming(true)}
          >
            <Trash size={14} aria-hidden="true" />
          </button>
        </div>
      </div>

      {confirming ? (
        <Modal
          label="Konfirmasi"
          title="Hapus host ini?"
          description={`${host.label} akan dihapus dari database. Kredensial yang terkait tidak ikut terhapus.`}
          width={440}
          accent="var(--flare)"
          onClose={() => setConfirming(false)}
          footer={
            <>
              <button className="btn ghost" onClick={() => setConfirming(false)}>
                Batal
              </button>
              <button
                className="btn danger"
                onClick={() => {
                  setConfirming(false);
                  void deleteHost(host.id);
                }}
              >
                Hapus
              </button>
            </>
          }
        >
          <div className="note">
            <Warning size={16} aria-hidden="true" style={{ color: "var(--amber)" }} />
            Tindakan ini tidak bisa dibatalkan dari UI.
          </div>
        </Modal>
      ) : null}
    </aside>
  );
}