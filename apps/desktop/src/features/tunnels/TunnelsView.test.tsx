import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import type { TunnelDto } from "../../lib/types";
import { useStore } from "../../store";

const tunnelList = vi.fn();
const tunnelStart = vi.fn();
const tunnelStop = vi.fn();
vi.mock("../../lib/ipc", async () => {
  const actual = await vi.importActual<typeof import("../../lib/ipc")>("../../lib/ipc");
  return {
    ...actual,
    api: {
      ...actual.api,
      tunnelList: () => tunnelList(),
      tunnelStart: (input: unknown) => tunnelStart(input),
      tunnelStop: (id: string) => tunnelStop(id),
    },
  };
});

const { TunnelsView } = await import("./TunnelsView");

const tunnel: TunnelDto = {
  id: "t1",
  sessionId: "sess-1",
  kind: "local",
  bindAddress: "127.0.0.1:54321",
  targetHost: "127.0.0.1",
  targetPort: 5432,
  accepted: 3,
};

describe("TunnelsView", () => {
  beforeEach(() => {
    tunnelList.mockReset();
    tunnelStart.mockReset();
    tunnelStop.mockReset();
    tunnelList.mockResolvedValue([]);
    useStore.setState({
      tunnels: [],
      tabs: [
        { id: "home", kind: "home", title: "Beranda", color: "var(--acc)" },
        {
          id: "sess-1",
          kind: "session",
          sessionKind: "ssh",
          hostId: "h1",
          title: "prod-db-01",
          color: "var(--acc)",
          status: "online",
        },
      ],
      activeTabId: "sess-1",
    });
  });

  it("offers a form once an SSH session exists", async () => {
    render(<TunnelsView />);
    expect(await screen.findByLabelText("Sesi")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Port lokal" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "SOCKS5" })).toBeTruthy();
  });

  it("hides the target fields for a SOCKS tunnel", async () => {
    render(<TunnelsView />);
    await screen.findByLabelText("Sesi");
    expect(screen.getByLabelText("Host tujuan")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "SOCKS5" }));
    expect(screen.queryByLabelText("Host tujuan")).toBeNull();
    expect(screen.queryByLabelText("Port tujuan")).toBeNull();
    expect(screen.getByLabelText("Port lokal")).toBeTruthy();
  });

  it("starts a dynamic tunnel without a target", async () => {
    tunnelStart.mockResolvedValue({ ...tunnel, kind: "dynamic", targetHost: null, targetPort: null });
    render(<TunnelsView />);
    await screen.findByLabelText("Sesi");

    fireEvent.click(screen.getByRole("button", { name: "SOCKS5" }));
    fireEvent.click(screen.getByRole("button", { name: "Mulai" }));

    await waitFor(() =>
      expect(tunnelStart).toHaveBeenCalledWith({
        sessionId: "sess-1",
        kind: "dynamic",
        targetHost: null,
        targetPort: null,
        bindHost: "127.0.0.1",
        bindPort: null,
      }),
    );
  });

  it("refuses a local tunnel without a target", async () => {
    render(<TunnelsView />);
    await screen.findByLabelText("Sesi");
    fireEvent.click(screen.getByRole("button", { name: "Mulai" }));

    expect((await screen.findByRole("alert")).textContent).toContain("Host tujuan wajib diisi.");
    expect(tunnelStart).not.toHaveBeenCalled();
  });

  it("lists a running tunnel and stops it", async () => {
    // The view polls the backend on mount, so the mock has to agree with the
    // store or the row is replaced by an empty list a tick later.
    tunnelList.mockResolvedValue([tunnel]);
    tunnelStop.mockResolvedValue(null);
    render(<TunnelsView />);

    expect(await screen.findByText("127.0.0.1:54321")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Hentikan tunnel 127.0.0.1:54321" }));
    await waitFor(() => expect(tunnelStop).toHaveBeenCalledWith("t1"));
  });
});