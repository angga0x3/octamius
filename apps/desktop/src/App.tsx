import { useEffect } from "react";

import { Toasts } from "./components/Toasts";
import { LockScreen } from "./features/lock/LockScreen";
import { CommandPalette } from "./features/palette/CommandPalette";
import { SettingsView } from "./features/settings/SettingsView";
import { HostForm } from "./features/hosts/HostForm";
import { HostsView } from "./features/hosts/HostsView";
import { LineForm } from "./features/hosts/LineForm";
import { PlanView } from "./features/session/PlanView";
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
  const tabs = useStore((state) => state.tabs);
  const activeTabId = useStore((state) => state.activeTabId);
  const paletteOpen = useStore((state) => state.paletteOpen);
  const hostForm = useStore((state) => state.hostForm);
  const lineForm = useStore((state) => state.lineForm);
  const boot = useStore((state) => state.boot);
  const togglePalette = useStore((state) => state.togglePalette);
  const lock = useStore((state) => state.lock);

  useEffect(() => {
    void boot();
  }, [boot]);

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
      if (event.key === "/" && !isTyping(event.target)) {
        event.preventDefault();
        document.getElementById("host-search")?.focus();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [status, togglePalette, lock]);

  const activeTab = tabs.find((tab) => tab.id === activeTabId);
  const planHostId = activeTab?.kind === "plan" ? activeTab.hostId : undefined;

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
          ) : planHostId ? (
            <PlanView hostId={planHostId} />
          ) : view === "settings" ? (
            <SettingsView />
          ) : (
            <HostsView />
          )}
        </main>
      </div>
      <StatusBar />

      {status !== "unlocked" ? <LockScreen /> : null}
      {status === "unlocked" && paletteOpen ? <CommandPalette /> : null}
      {status === "unlocked" && hostForm.open ? <HostForm /> : null}
      {status === "unlocked" && lineForm ? <LineForm /> : null}
      <Toasts />
    </div>
  );
}