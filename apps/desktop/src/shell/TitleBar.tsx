import { SquaresFour, Plus, Minus, Square, X } from "@phosphor-icons/react";
import { getCurrentWindow } from "@tauri-apps/api/window";

import { IS_TAURI } from "../lib/ipc";
import { useStore } from "../store";

export function Logo() {
  return (
    <svg viewBox="0 0 28 28" width="22" height="22" aria-hidden="true">
      <rect x=".5" y=".5" width="27" height="27" rx="7" fill="var(--ink-2)" stroke="var(--line)" />
      <path
        d="M7 19h5l5-10h4"
        stroke="var(--acc)"
        strokeWidth="2.4"
        strokeLinecap="round"
        strokeLinejoin="round"
        fill="none"
      />
      <circle cx="7" cy="19" r="2.6" fill="var(--ink-0)" stroke="var(--acc)" strokeWidth="2" />
      <circle cx="21" cy="9" r="2.8" fill="var(--acc)" />
    </svg>
  );
}

function windowHandle() {
  return IS_TAURI ? getCurrentWindow() : null;
}

export function TitleBar() {
  const tabs = useStore((state) => state.tabs);
  const activeTabId = useStore((state) => state.activeTabId);
  const activateTab = useStore((state) => state.activateTab);
  const closeTab = useStore((state) => state.closeTab);
  const togglePalette = useStore((state) => state.togglePalette);
  const toast = useStore((state) => state.toast);

  const win = windowHandle();
  const desktopOnly = "Hanya tersedia di aplikasi desktop";

  return (
    <header className="titlebar" data-tauri-drag-region>
      <div className="brand" data-tauri-drag-region>
        <Logo />
        <span className="wordmark">
          lintas<i>.</i>
        </span>
      </div>

      <div className="tabs" role="tablist" aria-label="Tab">
        {tabs.map((tab) => (
          <div
            key={tab.id}
            role="tab"
            aria-selected={activeTabId === tab.id}
            tabIndex={0}
            className={tab.kind === "home" ? "tab home" : "tab"}
            style={{ ["--c" as string]: tab.color }}
            onClick={() => activateTab(tab.id)}
            onKeyDown={(event) => {
              if (event.key === "Enter" || event.key === " ") {
                event.preventDefault();
                activateTab(tab.id);
              }
            }}
            onAuxClick={(event) => {
              if (event.button === 1) closeTab(tab.id);
            }}
          >
            {tab.kind === "home" ? (
              <SquaresFour size={15} aria-hidden="true" />
            ) : (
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
            )}
            {tab.kind === "home" ? (
              <span className="hidden">Beranda</span>
            ) : (
              <span className="tname">{tab.title}</span>
            )}
            {tab.kind === "home" ? null : (
              <button
                className="tx"
                aria-label={`Tutup tab ${tab.title}`}
                onClick={(event) => {
                  event.stopPropagation();
                  closeTab(tab.id);
                }}
              >
                <X size={11} aria-hidden="true" />
              </button>
            )}
          </div>
        ))}
      </div>

      <button
        className="ib newtab"
        title="Host baru"
        aria-label="Host baru"
        onClick={() => useStore.getState().openHostForm()}
      >
        <Plus size={16} aria-hidden="true" />
      </button>

      <div className="sp" />

      <button className="jump" onClick={() => togglePalette(true)}>
        <span className="pr" aria-hidden="true">
          ›
        </span>
        Lompat ke host atau aksi…
        <span className="kbd">Ctrl K</span>
      </button>

      <div className="winbtns">
        <button
          title={win ? "Minimize" : desktopOnly}
          aria-label="Minimize"
          disabled={!win}
          onClick={() => void win?.minimize()}
        >
          <Minus size={14} aria-hidden="true" />
        </button>
        <button
          title={win ? "Maximize" : desktopOnly}
          aria-label="Maximize"
          disabled={!win}
          onClick={() => void win?.toggleMaximize()}
        >
          <Square size={12} aria-hidden="true" />
        </button>
        <button
          className="cls"
          title={win ? "Tutup" : desktopOnly}
          aria-label="Tutup jendela"
          onClick={() => {
            if (win) void win.close();
            else toast("info", "Tombol jendela hanya aktif di aplikasi desktop.");
          }}
        >
          <X size={14} aria-hidden="true" />
        </button>
      </div>
    </header>
  );
}