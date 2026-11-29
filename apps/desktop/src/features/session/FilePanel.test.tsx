import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { IpcError } from "../../lib/ipc";

const openDialog = vi.fn();
const saveDialog = vi.fn();
vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: (...args: unknown[]) => openDialog(...args),
  save: (...args: unknown[]) => saveDialog(...args),
}));

const list = vi.fn();
const stat = vi.fn();
const mkdir = vi.fn();
const rename = vi.fn();
const remove = vi.fn();
const download = vi.fn();
const upload = vi.fn();
vi.mock("../../lib/sftp", async () => {
  const actual = await vi.importActual<typeof import("../../lib/sftp")>("../../lib/sftp");
  return {
    ...actual,
    sftp: {
      list: (...args: unknown[]) => list(...args),
      stat: (...args: unknown[]) => stat(...args),
      mkdir: (...args: unknown[]) => mkdir(...args),
      rename: (...args: unknown[]) => rename(...args),
      remove: (...args: unknown[]) => remove(...args),
      download: (...args: unknown[]) => download(...args),
      upload: (...args: unknown[]) => upload(...args),
    },
  };
});

const { FilePanel } = await import("./FilePanel");

const entries = [
  {
    name: "app",
    path: "/srv/app",
    kind: "directory" as const,
    size: 4096,
    mode: 0o755,
    modifiedAt: Date.now(),
  },
  {
    name: "notes.txt",
    path: "/srv/notes.txt",
    kind: "file" as const,
    size: 2048,
    mode: 0o644,
    modifiedAt: Date.now(),
  },
];

describe("FilePanel", () => {
  beforeEach(() => {
    openDialog.mockReset();
    saveDialog.mockReset();
    list.mockReset();
    stat.mockReset();
    mkdir.mockReset();
    rename.mockReset();
    remove.mockReset();
    download.mockReset();
    upload.mockReset();
    stat.mockReset();
    stat.mockResolvedValue(null);
  });

  it("lists directories and files from the session", async () => {
    list.mockResolvedValue(entries);
    render(<FilePanel sessionId="sess-1" onClose={() => {}} />);

    expect(await screen.findByText("app")).toBeTruthy();
    expect(screen.getByText("notes.txt")).toBeTruthy();
    expect(screen.getByText("2.0 KB")).toBeTruthy();
    expect(list).toHaveBeenCalledWith("sess-1", "/");
  });

  it("says so when the directory is empty", async () => {
    list.mockResolvedValue([]);
    render(<FilePanel sessionId="sess-1" onClose={() => {}} />);
    expect(await screen.findByText("Folder ini kosong.")).toBeTruthy();
  });

  it("shows a server error instead of an empty list", async () => {
    list.mockRejectedValue(new IpcError("ditolak server: permission", "denied"));
    render(<FilePanel sessionId="sess-1" onClose={() => {}} />);

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("permission");
    expect(screen.queryByText("Folder ini kosong.")).toBeNull();
  });

  it("creates a folder in the open directory", async () => {
    list.mockResolvedValue(entries);
    mkdir.mockResolvedValue(null);
    render(<FilePanel sessionId="sess-1" onClose={() => {}} />);

    await screen.findByText("app");
    fireEvent.click(screen.getByRole("button", { name: "Folder" }));
    const input = await screen.findByLabelText("Nama");
    fireEvent.change(input, { target: { value: "logs" } });
    fireEvent.click(screen.getByRole("button", { name: "Simpan" }));

    await waitFor(() => expect(mkdir).toHaveBeenCalledWith("sess-1", "/logs"));
    await waitFor(() => expect(list).toHaveBeenCalledTimes(2));
  });

  it("refuses a name with a slash before calling the server", async () => {
    list.mockResolvedValue(entries);
    render(<FilePanel sessionId="sess-1" onClose={() => {}} />);

    await screen.findByText("app");
    fireEvent.click(screen.getByRole("button", { name: "Folder" }));
    fireEvent.change(await screen.findByLabelText("Nama"), { target: { value: "a/b" } });
    fireEvent.click(screen.getByRole("button", { name: "Simpan" }));

    await screen.findByText(/tidak boleh kosong atau mengandung garis miring/);
    expect(mkdir).not.toHaveBeenCalled();
  });

  it("downloads a file to the path the save dialog returns", async () => {
    list.mockResolvedValue(entries);
    saveDialog.mockResolvedValue("/home/u/notes.txt");
    download.mockResolvedValue(2048);
    render(<FilePanel sessionId="sess-1" onClose={() => {}} />);

    await screen.findByText("notes.txt");
    fireEvent.click(screen.getByRole("button", { name: "Unduh notes.txt" }));

    await waitFor(() =>
      expect(download).toHaveBeenCalledWith(
        "sess-1",
        "/srv/notes.txt",
        "/home/u/notes.txt",
        expect.any(Function),
      ),
    );
  });

  it("uploads a new name without asking", async () => {
    list.mockResolvedValue([]);
    openDialog.mockResolvedValue("/home/u/fresh.txt");
    upload.mockResolvedValue(12);
    render(<FilePanel sessionId="sess-1" onClose={() => {}} />);

    await screen.findByText("Folder ini kosong.");
    fireEvent.click(screen.getByRole("button", { name: "Unggah" }));

    await waitFor(() =>
      expect(upload).toHaveBeenCalledWith(
        "sess-1",
        "/home/u/fresh.txt",
        "/fresh.txt",
        expect.any(Function),
      ),
    );
    expect(screen.queryByText("Timpa berkas")).toBeNull();
  });

  it("asks before replacing a file that already exists", async () => {
    list.mockResolvedValue([]);
    openDialog.mockResolvedValue("/home/u/notes.txt");
    stat.mockResolvedValue({ ...entries[1], path: "/notes.txt" });
    upload.mockResolvedValue(14);
    render(<FilePanel sessionId="sess-1" onClose={() => {}} />);

    await screen.findByText("Folder ini kosong.");
    fireEvent.click(screen.getByRole("button", { name: "Unggah" }));

    await screen.findByText("Timpa berkas");
    expect(stat).toHaveBeenCalledWith("sess-1", "/notes.txt");
    expect(upload).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "Timpa" }));
    await waitFor(() => expect(upload).toHaveBeenCalledTimes(1));
  });

  it("cancelling the overwrite leaves the server alone", async () => {
    list.mockResolvedValue([]);
    openDialog.mockResolvedValue("/home/u/notes.txt");
    stat.mockResolvedValue({ ...entries[1], path: "/notes.txt" });
    render(<FilePanel sessionId="sess-1" onClose={() => {}} />);

    await screen.findByText("Folder ini kosong.");
    fireEvent.click(screen.getByRole("button", { name: "Unggah" }));
    await screen.findByText("Timpa berkas");
    fireEvent.click(screen.getByRole("button", { name: "Batal" }));

    await waitFor(() => expect(screen.queryByText("Timpa berkas")).toBeNull());
    expect(upload).not.toHaveBeenCalled();
  });

  it("deletes only after the confirmation dialog", async () => {
    list.mockResolvedValue(entries);
    remove.mockResolvedValue(null);
    render(<FilePanel sessionId="sess-1" onClose={() => {}} />);

    await screen.findByText("notes.txt");
    fireEvent.click(screen.getByRole("button", { name: "Hapus notes.txt" }));
    expect(remove).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "Hapus" }));
    await waitFor(() =>
      expect(remove).toHaveBeenCalledWith("sess-1", "/srv/notes.txt", false),
    );
  });
});