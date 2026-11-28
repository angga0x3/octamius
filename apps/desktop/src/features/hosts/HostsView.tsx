import { Plus } from "@phosphor-icons/react";

import { AUTH_LABEL } from "../../lib/types";
import { address, formatRelative } from "../../lib/format";
import { groupOf, useStore } from "../../store";
import { Inspector } from "./Inspector";
import { RouteMap } from "./RouteMap";

export function HostsView() {
  const hosts = useStore((state) => state.hosts);
  const groups = useStore((state) => state.groups);
  const query = useStore((state) => state.query);
  const lineFilter = useStore((state) => state.lineFilter);
  const tagFilter = useStore((state) => state.tagFilter);
  const mode = useStore((state) => state.mode);
  const view = useStore((state) => state.view);
  const setQuery = useStore((state) => state.setQuery);
  const setTagFilter = useStore((state) => state.setTagFilter);
  const setMode = useStore((state) => state.setMode);
  const selectedHostId = useStore((state) => state.selectedHostId);
  const selectHost = useStore((state) => state.selectHost);
  const openPlan = useStore((state) => state.openPlan);
  const openHostForm = useStore((state) => state.openHostForm);

  const needle = query.trim().toLowerCase();
  const visible = hosts.filter((host) => {
    if (lineFilter && host.groupId !== lineFilter) return false;
    if (tagFilter && !host.tags.includes(tagFilter)) return false;
    if (!needle) return true;
    const haystack = `${host.label} ${host.hostname} ${host.username ?? ""} ${host.tags.join(" ")}`;
    return haystack.toLowerCase().includes(needle);
  });

  const tags = [...new Set(hosts.flatMap((host) => host.tags))].sort();
  const lineName = groups.find((group) => group.id === lineFilter)?.name;

  return (
    <div className="hostsview" hidden={view !== "hosts"}>
      <div className="hcol">
        <div className="vhead">
          <div className="vtop">
            <span className="lbl">01 · Host</span>
            <span className="sp" />
            <div className="seg" role="group" aria-label="Mode tampilan">
              <button
                aria-pressed={mode === "board"}
                className={mode === "board" ? "on" : ""}
                onClick={() => setMode("board")}
              >
                Daftar
              </button>
              <button
                aria-pressed={mode === "map"}
                className={mode === "map" ? "on" : ""}
                onClick={() => setMode("map")}
              >
                Peta rute
              </button>
            </div>
            <button className="btn pri" onClick={() => openHostForm()}>
              <Plus size={14} aria-hidden="true" />
              Host
            </button>
          </div>

          <h1 className="vtitle">
            {tagFilter ? (
              <>
                <em>#</em>
                {tagFilter}
                <sup>{visible.length}</sup>
              </>
            ) : lineName ? (
              <>
                {lineName} <em>line</em>
                <sup>{visible.length}</sup>
              </>
            ) : (
              <>
                Semua <em>host</em>
                <sup>{visible.length}</sup>
              </>
            )}
          </h1>

          <div className="meta">
            <span>
              <b>{visible.length}</b> host
            </span>
            <span>
              <b>{hosts.filter((host) => host.jumpHostIds.length > 0).length}</b> via jump host
            </span>
            <span>
              <b>{hosts.filter((host) => host.authMethod === "agent").length}</b> memakai agent
            </span>
            <span>
              <b>{hosts.filter((host) => host.lastConnectedAt === null).length}</b> belum pernah
              dibuka
            </span>
          </div>

          <label className="search">
            <svg width="17" height="17" viewBox="0 0 24 24" aria-hidden="true" fill="none">
              <circle cx="11" cy="11" r="7" stroke="var(--bone-3)" strokeWidth="2" />
              <path d="M16.5 16.5 21 21" stroke="var(--bone-3)" strokeWidth="2" strokeLinecap="round" />
            </svg>
            <input
              id="host-search"
              placeholder="Cari host, IP, user, atau #tag"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              spellCheck={false}
              autoComplete="off"
            />
            <span className="kbd">/</span>
          </label>

          {tags.length > 0 ? (
            <div className="tags">
              {tags.map((tag) => (
                <button
                  key={tag}
                  className="tag"
                  aria-pressed={tagFilter === tag}
                  onClick={() => setTagFilter(tagFilter === tag ? null : tag)}
                >
                  #{tag}
                </button>
              ))}
            </div>
          ) : null}
        </div>

        {visible.length === 0 ? (
          <div className="empty">
            <div className="serif">
              {hosts.length === 0 ? "Belum ada host." : "Tidak ada rute yang cocok."}
            </div>
            <p>
              {hosts.length === 0
                ? "Tambahkan host pertama. Impor dari ~/.ssh/config menyusul bersama modul impor."
                : "Coba kata kunci lain atau lepaskan filter tag."}
            </p>
            <button className="btn" style={{ marginTop: 18 }} onClick={() => openHostForm()}>
              <Plus size={14} aria-hidden="true" />
              Host baru
            </button>
          </div>
        ) : mode === "map" ? (
          <div className="mapwrap">
            <RouteMap
              hosts={visible}
              groups={groups}
              selectedId={selectedHostId}
              onSelect={selectHost}
              onOpen={openPlan}
            />
          </div>
        ) : (
          <div className="board">
            <div className="bhead">
              <span className="lbl">Line</span>
              <span className="lbl">Host</span>
              <span className="lbl">Alamat</span>
              <span className="lbl">Rute</span>
              <span className="lbl">Autentikasi</span>
              <span className="lbl">Terakhir</span>
              <span />
            </div>
            {visible.map((host) => {
              const group = groupOf(groups, host);
              const jumps = host.jumpHostIds
                .map((id) => hosts.find((row) => row.id === id))
                .filter((row): row is NonNullable<typeof row> => Boolean(row));
              return (
                <button
                  key={host.id}
                  className="brow"
                  aria-selected={selectedHostId === host.id}
                  onFocus={() => selectHost(host.id)}
                  onClick={() => selectHost(host.id)}
                  onDoubleClick={() => openPlan(host.id)}
                  title="Klik untuk memilih, klik-ganda untuk membuka rencana koneksi"
                >
                  <span
                    className="line-badge"
                    style={{ ["--c" as string]: group?.color ?? "var(--bone-3)" }}
                  >
                    {group?.code ?? "?"}
                  </span>
                  <span style={{ minWidth: 0 }}>
                    <span className="hname">{host.label}</span>
                    <span className="htags">
                      {host.tags.length > 0 ? host.tags.map((tag) => `#${tag}`).join("  ") : "tanpa tag"}
                    </span>
                  </span>
                  <span className="addr">{address(host)}</span>
                  <span className="rmini">
                    {jumps.length > 0
                      ? `via ${jumps.map((jump) => jump.label).join(" → ")}`
                      : "langsung"}
                  </span>
                  <span className="rmini" style={{ color: "var(--bone-2)" }}>
                    {AUTH_LABEL[host.authMethod]}
                  </span>
                  <span className="rmini" style={{ color: "var(--bone-3)" }}>
                    {formatRelative(host.lastConnectedAt)}
                  </span>
                  <span className="go" aria-hidden="true">
                    <svg width="14" height="14" viewBox="0 0 24 24" fill="none">
                      <path
                        d="M5 12h13m0 0-5-5m5 5-5 5"
                        stroke="currentColor"
                        strokeWidth="2"
                        strokeLinecap="round"
                        strokeLinejoin="round"
                      />
                    </svg>
                  </span>
                </button>
              );
            })}
          </div>
        )}
      </div>
      <Inspector />
    </div>
  );
}