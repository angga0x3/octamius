import type { SessionHandle, SessionHandlers } from "./session";

/** A stand-in PTY for the browser development bridge.
 *
 * It exists so the terminal component can be exercised without the desktop
 * shell. It says what it is, it never pretends to run anything, and the status
 * bar already labels the whole session as a dev bridge. */
export function startDemoShell(_profileId: string, handlers: SessionHandlers): SessionHandle {
  const encoder = new TextEncoder();
  let closed = false;
  let line = "";

  const write = (text: string) => {
    if (!closed) handlers.onData(encoder.encode(text));
  };
  const prompt = () => write("\r\n\x1b[1;32mdev@lintas\x1b[0m:\x1b[1;34m~\x1b[0m$ ");
  const close = () => {
    if (closed) return;
    closed = true;
    handlers.onClosed();
  };

  setTimeout(() => {
    write("\x1b[2mdemo shell \x1b[0m\x1b[2m·\x1b[0m\x1b[2m tidak terhubung ke mesin mana pun (`help`)\x1b[0m");
    prompt();
  }, 120);

  const run = (command: string) => {
    const trimmed = command.trim();
    if (trimmed === "exit") {
      write("\r\n");
      close();
      return;
    }
    if (trimmed === "clear") {
      write("\x1b[2J\x1b[3J\x1b[H");
      return;
    }
    if (trimmed === "help") {
      write("\r\n\x1b[2mperintah yang dikenali: help, clear, exit\x1b[0m");
    } else if (trimmed.length > 0) {
      write(`\r\n\x1b[2m(demo) "${trimmed}" tidak dijalankan\x1b[0m`);
    }
    prompt();
  };

  return {
    write: async (data) => {
      const text = new TextDecoder().decode(data);
      for (const char of text) {
        if (char === "\r") {
          write("\r\n");
          const command = line;
          line = "";
          run(command);
        } else if (char === "\u007f") {
          if (line.length > 0) {
            line = line.slice(0, -1);
            write("\b \b");
          }
        } else if (char === "\u0003") {
          line = "";
          write("^C");
          prompt();
        } else if (char >= " ") {
          line += char;
          write(char);
        }
      }
    },
    resize: async () => {},
    ack: () => {},
    close: async () => close(),
  } satisfies SessionHandle & { profileId?: string };
}