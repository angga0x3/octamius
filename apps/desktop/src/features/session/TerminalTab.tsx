import { useEffect, useRef } from "react";
import { FitAddon } from "@xterm/addon-fit";
import { WebglAddon } from "@xterm/addon-webgl";
import { Terminal, type ITerminalAddon } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";

import {
  SessionError,
  openLocalSession,
  openSshSession,
  trustHostKey,
  type SessionHandle,
} from "../../lib/session";
import { THEMES } from "../../theme";
import { useStore, type Tab } from "../../store";
import { askHostKey, askPassword } from "./prompts";

function xtermTheme(name: string) {
  const theme = THEMES[name] ?? THEMES.Ink!;
  return {
    background: theme.bg,
    foreground: theme.fg,
    cursor: theme.green,
    selectionBackground: "#3a4034",
    black: theme.bg,
    red: theme.red,
    green: theme.green,
    yellow: theme.yellow,
    blue: theme.blue,
    magenta: theme.magenta,
    cyan: theme.cyan,
    white: theme.fg,
    brightBlack: theme.dim,
    brightRed: theme.red,
    brightGreen: theme.green,
    brightYellow: theme.yellow,
    brightBlue: theme.blue,
    brightMagenta: theme.magenta,
    brightCyan: theme.cyan,
    brightWhite: theme.fg,
  };
}

export function TerminalTab({ tab, active }: { tab: Tab; active: boolean }) {
  const container = useRef<HTMLDivElement>(null);
  const terminal = useRef<Terminal | null>(null);
  const fit = useRef<FitAddon | null>(null);
  const handle = useRef<SessionHandle | null>(null);
  const theme = useStore((state) => state.theme);
  const setTabStatus = useStore((state) => state.setTabStatus);

  useEffect(() => {
    const element = container.current;
    if (!element) return;

    const term = new Terminal({
      fontFamily: '"Geist Mono", "Cascadia Code", Consolas, monospace',
      fontSize: 13,
      lineHeight: 1.35,
      cursorBlink: true,
      scrollback: 10_000,
      allowProposedApi: true,
      theme: xtermTheme(useStore.getState().theme),
    });
    const fitAddon = new FitAddon();
    term.loadAddon(fitAddon);
    term.open(element);
    terminal.current = term;
    fit.current = fitAddon;

    let disposed = false;

    const fitNow = () => {
      try {
        fitAddon.fit();
      } catch {
        // A hidden pane has zero size; fitting it throws. It will fit on show.
      }
    };
    fitNow();

    const handlers = {
      onData: (bytes: Uint8Array) => {
        if (disposed) return;
        // The ack is what lets the backend send the next batch.
        term.write(bytes, () => handle.current?.ack());
      },
      onClosed: () => {
        if (disposed) return;
        term.write("\r\n\x1b[2m[session berakhir]\x1b[0m\r\n");
        setTabStatus(tab.id, "closed");
      },
    };

    const start = async (): Promise<SessionHandle> => {
      if (tab.sessionKind === "local") {
        const profileId = tab.profileId ?? "";
        return openLocalSession(profileId, term.cols, term.rows, handlers);
      }

      const host = useStore
        .getState()
        .hosts.find((row) => row.id === tab.hostId);
      let password: string | null = null;
      const hopPasswords: Record<string, string> = {};

      // One prompt per unknown host key and per hop that asks for a password.
      // The cap is a loop guard, not a policy: a two hop chain needs two host
      // keys plus at most one password per hop.
      for (let attempt = 0; attempt < 8; attempt += 1) {
        try {
          return await openSshSession(
            tab.hostId ?? "",
            term.cols,
            term.rows,
            password,
            hopPasswords,
            handlers,
          );
        } catch (error) {
          const failure = error as SessionError;
          if (failure.code === "host_key_unknown" && failure.presented && host) {
            // A hop's key must be trusted against the hop's address, never the
            // target's, or known_hosts ends up with the bastion key on the web
            // server's row.
            const hop = failure.hop;
            const hostname = hop?.hostname ?? host.hostname;
            const port = hop?.port ?? host.port;
            const where = hop ? `${hop.label} (${hostname}:${port})` : hostname;
            const trusted = await askHostKey(where, port, failure.presented);
            if (!trusted) throw failure;
            await trustHostKey(hostname, port, failure.presented);
            continue;
          }
          if (failure.code === "hop_password_required" && failure.hop) {
            const secret = await askPassword(failure.hop.label);
            if (secret === null) throw failure;
            hopPasswords[failure.hop.id] = secret;
            continue;
          }
          if (failure.code === "password_required" && host) {
            password = await askPassword(host.label);
            if (password === null) throw failure;
            continue;
          }
          throw failure;
        }
      }
      throw new SessionError("retry", "terlalu banyak percobaan");
    };

    void start()
      .then((session) => {
        if (disposed) {
          void session.close();
          return;
        }
        handle.current = session;
        setTabStatus(tab.id, "online");
        fitNow();
        void session.resize(term.cols, term.rows);
        term.focus();
      })
      .catch((error: unknown) => {
        if (disposed) return;
        const failure = error as SessionError;
        term.write(
          `\r\n\x1b[31m${failure.message ?? "sesi gagal"}\x1b[0m\r\n` +
            (failure.code === "dev_bridge"
              ? "\x1b[2mJalankan lewat `pnpm tauri dev` untuk sesi sungguhan.\x1b[0m\r\n"
              : ""),
        );
        setTabStatus(tab.id, "error");
      });

    const input = term.onData((data) => {
      const bytes = new TextEncoder().encode(data);
      void handle.current?.write(bytes);
    });

    const onResize = () => {
      fitNow();
      if (term.cols > 0 && term.rows > 0) void handle.current?.resize(term.cols, term.rows);
    };
    const observer = new ResizeObserver(onResize);
    observer.observe(element);

    return () => {
      disposed = true;
      observer.disconnect();
      input.dispose();
      void handle.current?.close();
      handle.current = null;
      term.dispose();
      terminal.current = null;
      fit.current = null;
    };
    // Recreating the terminal on tab identity is the point; tab status changes
    // must not tear down a live session.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tab.id]);

  // The renderer pool from ADR-0004, at the smallest useful size: only the
  // visible terminal holds a GPU context. Hidden tabs fall back to the DOM
  // renderer, which is what keeps 50 tabs from exhausting Chromium's ~16 WebGL
  // contexts.
  useEffect(() => {
    const term = terminal.current;
    if (!term || !active) return;
    let addon: ITerminalAddon | null = null;
    try {
      const candidate = new WebglAddon();
      term.loadAddon(candidate);
      addon = candidate;
    } catch {
      // No WebGL: xterm keeps its DOM renderer, which is slower but correct.
    }
    return () => {
      addon?.dispose();
    };
  }, [active]);

  useEffect(() => {
    if (active) {
      if (terminal.current) terminal.current.options.theme = xtermTheme(theme);
      try {
        fit.current?.fit();
      } catch {
        // ignored, see fitNow
      }
      terminal.current?.focus();
    }
  }, [active, theme]);

  return <div ref={container} className="termhost" />;
}
