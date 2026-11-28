import { useEffect, useMemo, useRef, useState } from "react";
import { CaretRight, Lightning, MagnifyingGlass } from "@phosphor-icons/react";

import { fuzzyScore, parseTarget } from "../../lib/format";
import { AUTH_LABEL } from "../../lib/types";
import { groupOf, useStore } from "../../store";

interface Item {
  group: string;
  label: string;
  sub?: string;
  badge?: { code: string; color: string };
  action: () => void;
}

export function CommandPalette() {
  const hosts = useStore((state) => state.hosts);
  const groups = useStore((state) => state.groups);
  const openPlan = useStore((state) => state.openPlan);
  const openHostForm = useStore((state) => state.openHostForm);
  const setView = useStore((state) => state.setView);
  const setLineFilter = useStore((state) => state.setLineFilter);
  const togglePalette = useStore((state) => state.togglePalette);
  const lock = useStore((state) => state.lock);

  const [query, setQuery] = useState("");
  const [index, setIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);

  const items = useMemo<Item[]>(() => {
    const build: Item[] = [];
    // A bare word is a search, not a host: "prod" must filter the list instead
    // of proposing a connection to a machine named prod.
    const target = /[@:.]/.test(query) ? parseTarget(query) : null;
    const close = () => togglePalette(false);

    if (target) {
      build.push({
        group: "Quick connect",
        label: `${target.username ?? "user"}@${target.hostname}${target.port !== 22 ? `:${target.port}` : ""}`,
        sub: "isi form host dengan tujuan ini",
        action: () => {
          openHostForm(null, {
            label: target.hostname,
            hostname: target.hostname,
            port: target.port,
            username: target.username,
          });
          close();
        },
      });
    }

    const needle = query.trim();
    const ranked = hosts
      .map((host) => ({
        host,
        score: fuzzyScore(needle, `${host.label} ${host.hostname} ${host.username ?? ""} ${host.tags.join(" ")}`),
      }))
      .filter((row) => needle.length === 0 || row.score >= 0)
      .sort((a, b) => b.score - a.score);

    for (const { host } of ranked) {
      const group = groupOf(groups, host);
      build.push({
        group: needle.length > 0 ? "Host" : "Host",
        label: host.label,
        sub: `${host.username ?? "user"}@${host.hostname}:${host.port} · ${AUTH_LABEL[host.authMethod]}`,
        badge: group ? { code: group.code, color: group.color } : undefined,
        action: () => {
          openPlan(host.id);
          close();
        },
      });
    }

    const actions: Item[] = [
      {
        group: "Aksi",
        label: "Host baru",
        sub: "tambah tujuan ke vault",
        action: () => {
          openHostForm();
          close();
        },
      },
      {
        group: "Aksi",
        label: "Semua host",
        action: () => {
          setView("hosts");
          setLineFilter(null);
          close();
        },
      },
      {
        group: "Aksi",
        label: "Pengaturan",
        action: () => {
          setView("settings");
          close();
        },
      },
      {
        group: "Aksi",
        label: "Kunci vault",
        sub: "Ctrl Shift L",
        action: () => {
          close();
          void lock();
        },
      },
    ];

    return [...build, ...actions.filter((item) => needle.length === 0 || fuzzyScore(needle, item.label) >= 0)];
  }, [hosts, groups, query, openPlan, openHostForm, setView, setLineFilter, togglePalette, lock]);

  useEffect(() => {
    setIndex(0);
  }, [query]);

  useEffect(() => {
    inputRef.current?.focus();
  }, []);

  useEffect(() => {
    const node = listRef.current?.querySelector<HTMLElement>(`[data-index="${index}"]`);
    node?.scrollIntoView({ block: "nearest" });
  }, [index]);

  const run = (item: Item | undefined) => {
    if (item) item.action();
  };

  return (
    <div
      className="palette"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) togglePalette(false);
      }}
    >
      <div className="pal" role="dialog" aria-modal="true" aria-label="Command palette">
        <div className="pal-in">
          <span className="pr" aria-hidden="true">
            ›
          </span>
          <input
            ref={inputRef}
            value={query}
            placeholder="host, aksi, atau user@host"
            aria-label="Cari host atau aksi"
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "ArrowDown") {
                event.preventDefault();
                setIndex((value) => Math.min(items.length - 1, value + 1));
              } else if (event.key === "ArrowUp") {
                event.preventDefault();
                setIndex((value) => Math.max(0, value - 1));
              } else if (event.key === "Enter") {
                event.preventDefault();
                run(items[index]);
              } else if (event.key === "Escape") {
                event.preventDefault();
                togglePalette(false);
              }
            }}
          />
          <span className="kbd">Esc</span>
        </div>

        <div className="plist" ref={listRef} role="listbox" aria-label="Hasil">
          {items.length === 0 ? (
            <div className="empty" style={{ padding: 40 }}>
              <div className="serif" style={{ fontSize: 24 }}>
                Tidak ada hasil.
              </div>
              <p className="mono" style={{ marginTop: 6, fontSize: 11 }}>
                coba ketik user@host untuk quick connect
              </p>
            </div>
          ) : (
            items.map((item, itemIndex) => {
              const header = itemIndex === 0 || items[itemIndex - 1]?.group !== item.group;
              return (
                <div key={`${item.group}-${item.label}-${itemIndex}`}>
                  {header ? <div className="pg lbl">{item.group}</div> : null}
                  <button
                    className="pitem"
                    role="option"
                    aria-selected={index === itemIndex}
                    data-index={itemIndex}
                    onMouseEnter={() => setIndex(itemIndex)}
                    onClick={() => run(item)}
                  >
                    <span className="pic" aria-hidden="true">
                      {item.badge ? (
                        <span className="line-badge" style={{ ["--c" as string]: item.badge.color }}>
                          {item.badge.code}
                        </span>
                      ) : item.group === "Quick connect" ? (
                        <Lightning size={15} style={{ color: "var(--acc)" }} />
                      ) : item.group === "Host" ? (
                        <CaretRight size={13} />
                      ) : (
                        <MagnifyingGlass size={14} />
                      )}
                    </span>
                    <span className="pl">
                      <div>{item.label}</div>
                      {item.sub ? <div className="s">{item.sub}</div> : null}
                    </span>
                  </button>
                </div>
              );
            })
          )}
        </div>

        <div className="pfoot">
          <span>
            <span className="kbd">↑</span> <span className="kbd">↓</span> pilih
          </span>
          <span>
            <span className="kbd">Enter</span> jalankan
          </span>
          <span className="sp" />
          <span className="mono">ketik user@host untuk quick connect</span>
        </div>
      </div>
    </div>
  );
}