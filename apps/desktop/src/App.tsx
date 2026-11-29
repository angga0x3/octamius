import { useEffect } from "react";

import { Toasts } from "./components/Toasts";
import { LockScreen } from "./features/lock/LockScreen";
import { CommandPalette } from "./features/palette/CommandPalette";
import { SettingsView } from "./features/settings/SettingsView";
import { HostForm } from "./features/hosts/HostForm";
import { HostsView } from "./features/hosts/HostsView";
import { KeychainView } from "./features/keychain/KeychainView";
import { TunnelsView } from "./features/tunnels/TunnelsView";
import { LineForm } from "./features/hosts/LineForm";
import { PlanView } from "./features/session/PlanView";
import { SessionLayer } from "./features/session/SessionLayer";
import { PromptLayer } from "./features/session/prompts";
import { Sidebar } from "./shell/Sidebar";
import { StatusBar } from "./shell/StatusBar";
import { TitleBar } from "./shell/TitleBar";
import { useStore } from "./store";

function isTyping(target: EventTarget | null): boolean {
  const element = target as HTMLElement | null;
  if (!element) return false;
  const tag = element.tagName;
  return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || element.isContentEditable;
}

export function App() {
  const status = useStore((state) => state.status);
  const view = useStore((state) => state.view);
  const paletteOpen = useStore((state) => state.paletteOpen);
  const hostForm = useStore((state) => state.hostForm);
  const lineForm = useStore((state) => state.lineForm);
  const boot = useStore((state) => state.boot);
  const loadShells = useStore((state) => state.loadShells);
  const togglePalette = useStore((state) => state.togglePalette);
  const lock = useStore((state) => state.lock);
  const activeTab = useStore((state) => state.tabs.find((tab) => tab.id === state.activeTabId));

  useEffect(() => {
    void boot();
  }, [boot]);

  useEffect(() => {
    if (status === "unlocked") void loadShells();
  }, [status, loadShells]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (status !== "unlocked") return;
      const command = event.ctrlKey || event.metaKey;

      if (command && event.key.toLowerCase() === "k") {
        event.preventDefault();
        togglePalette();
        return;
      }
      if (command && event.shiftKey && event.key.toLowerCase() === "l") {
        event.preventDefault();
        void lock();
        return;
      }
      if (command && event.shiftKey && event.key.toLowerCase() === "e") {
        const state = useStore.getState();
        const tab = state.tabs.find((row) => row.id === state.activeTabId);
        if (tab?.kind === "session" && tab.sessionKind === "ssh") {
          event.preventDefault();
          state.toggleFiles(tab.id);
        }
        return;
      }
      if (event.key === "/" && !isTyping(event.target)) {
        event.preventDefault();
        document.getElementById("host-search")?.focus();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [status, togglePalette, lock]);

  const planHostId = activeTab?.kind === "plan" ? activeTab.hostId : undefined;
  const sessionId = activeTab?.kind === "session" ? activeTab.id : null;

  return (
    <div className="app">
      <TitleBar />
      <div className="main">
        {status === "unlocked" ? (
          <Sidebar />
        ) : (
          <div className="side" aria-hidden="true" />
        )}
        <main className="stage">
          {status !== "unlocked" ? (
            <div className="empty" style={{ paddingTop: 120 }}>
              <div className="serif">Vault terkunci.</div>
              <p>Buka vault untuk melihat host dan memulai sesi.</p>
            </div>
          ) : (
            <>
              <div className="layer" hidden={activeTab?.kind !== "home"}>
                {view === "settings" ? (
                  <SettingsView />
                ) : view === "keychain" ? (
                  <KeychainView />
                ) : view === "tunnels" ? (
                  <TunnelsView />
                ) : (
                  <HostsView />
                )}
              </div>
              {planHostId ? (
                <div className="layer">
                  <PlanView hostId={planHostId} />
                </div>
              ) : null}
              <SessionLayer activeId={sessionId} />
            </>
          )}
        </main>
      </div>
      <StatusBar />

      {status !== "unlocked" ? <LockScreen /> : null}
      {status === "unlocked" && paletteOpen ? <CommandPalette /> : null}
      {status === "unlocked" && hostForm.open ? <HostForm /> : null}
      {status === "unlocked" && lineForm ? <LineForm /> : null}
      <PromptLayer />
      <Toasts />
    </div>
  );
}