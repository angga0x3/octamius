import { useCallback, useEffect, useRef, useState } from "react";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import {
  ArrowClockwise,
  ArrowUp,
  DownloadSimple,
  File as FileIcon,
  Folder,
  FolderPlus,
  Link as LinkIcon,
  PencilSimple,
  Trash,
  UploadSimple,
  X,
} from "@phosphor-icons/react";

import { Modal } from "../../components/Modal";
import { formatBytes, formatRelative } from "../../lib/format";
import { IpcError } from "../../lib/ipc";
import { baseName, joinPath, parentPath, sftp, type FileEntryDto } from "../../lib/sftp";
import { useStore } from "../../store";

type Upload = { local: string; remote: string };

type Dialog =
  | { kind: "mkdir" }
  | { kind: "rename"; entry: FileEntryDto }
  | { kind: "delete"; entry: FileEntryDto }
  | { kind: "overwrite"; files: Upload[] };

function message(error: unknown): string {
  if (error instanceof IpcError) return error.message;
  if (error instanceof Error) return error.message;
  return "operasi gagal";
}

function iconFor(kind: FileEntryDto["kind"]) {
  if (kind === "directory") return <Folder size={15} aria-hidden="true" />;
  if (kind === "symlink") return <LinkIcon size={15} aria-hidden="true" />;
  return <FileIcon size={15} aria-hidden="true" />;
}

export function FilePanel({ sessionId, onClose }: { sessionId: string; onClose: () => void }) {
  const toast = useStore((state) => state.toast);
  const [path, setPath] = useState("/");
  const [entries, setEntries] = useState<FileEntryDto[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [dialogValue, setDialogValue] = useState("");
  const [dialogError, setDialogError] = useState("");
  const [transfer, setTransfer] = useState<string | null>(null);
  const [transferred, setTransferred] = useState(0);
  const [pending, setPending] = useState<Upload[]>([]);
  const generation = useRef(0);

  const load = useCallback(
    async (target: string) => {
      const mine = ++generation.current;
      setLoading(true);
      setError("");
      try {
        const listing = await sftp.list(sessionId, target);
        if (mine !== generation.current) return;
        setEntries(listing);
        setPath(target);
      } catch (failure) {
        if (mine !== generation.current) return;
        setEntries([]);
        setError(message(failure));
      } finally {
        if (mine === generation.current) setLoading(false);
      }
    },
    [sessionId],
  );

  useEffect(() => {
    void load("/");
  }, [load]);

  const run = async (label: string, work: () => Promise<void>) => {
    setDialogError("");
    try {
      await work();
      setDialog(null);
    } catch (failure) {
      setDialogError(message(failure));
      toast("err", `${label}: ${message(failure)}`);
    }
  };

  const uploadAll = async (files: Upload[]) => {
    for (const file of files) {
      setTransfer(`naik · ${baseName(file.local)}`);
      setTransferred(0);
      try {
        const written = await sftp.upload(sessionId, file.local, file.remote, setTransferred);
        toast("ok", `${baseName(file.local)} diunggah (${formatBytes(written)}).`);
      } catch (failure) {
        toast("err", `unggah ${baseName(file.local)}: ${message(failure)}`);
      }
    }
    setTransfer(null);
    setPending([]);
    await load(path);
  };

  const upload = async () => {
    let picked: string | string[] | null = null;
    try {
      picked = await openDialog({ multiple: true, directory: false, title: "Unggah ke server" });
    } catch (failure) {
      toast("err", message(failure));
      return;
    }
    if (!picked) return;
    const files = (Array.isArray(picked) ? picked : [picked]).map((local) => ({
      local,
      remote: joinPath(path, baseName(local)),
    }));

    // The save dialog makes a download overwrite obvious. An upload has no such
    // moment, so one check per file is what stands between a stray drag and a
    // replaced config.
    const conflicts: Upload[] = [];
    try {
      for (const file of files) {
        if (await sftp.stat(sessionId, file.remote)) conflicts.push(file);
      }
    } catch (failure) {
      toast("err", message(failure));
      return;
    }

    if (conflicts.length > 0) {
      setPending(files);
      setDialogError("");
      setDialog({ kind: "overwrite", files: conflicts });
      return;
    }
    await uploadAll(files);
  };

  const download = async (entry: FileEntryDto) => {
    let target: string | null = null;
    try {
      target = await saveDialog({ defaultPath: entry.name, title: "Simpan berkas" });
    } catch (failure) {
      toast("err", message(failure));
      return;
    }
    if (!target) return;

    setTransfer(`turun · ${entry.name}`);
    setTransferred(0);
    try {
      const written = await sftp.download(sessionId, entry.path, target, setTransferred);
      toast("ok", `${entry.name} disimpan (${formatBytes(written)}).`);
    } catch (failure) {
      toast("err", `unduh ${entry.name}: ${message(failure)}`);
    } finally {
      setTransfer(null);
    }
  };

  const submitDialog = () => {
    if (!dialog) return;
    if (dialog.kind === "overwrite") {
      const files = pending;
      setDialog(null);
      void uploadAll(files);
      return;
    }
    if (dialog.kind === "delete") {
      void run("Hapus", async () => {
        await sftp.remove(sessionId, dialog.entry.path, dialog.entry.kind === "directory");
        toast("info", `${dialog.entry.name} dihapus.`);
        await load(path);
      });
      return;
    }

    const name = dialogValue.trim();
    if (name.length === 0 || name.includes("/")) {
      setDialogError("Nama berkas tidak boleh kosong atau mengandung garis miring.");
      return;
    }

    if (dialog.kind === "mkdir") {
      void run("Folder baru", async () => {
        await sftp.mkdir(sessionId, joinPath(path, name));
        toast("ok", `Folder ${name} dibuat.`);
        await load(path);
      });
    } else {
      void run("Ganti nama", async () => {
        await sftp.rename(sessionId, dialog.entry.path, joinPath(path, name));
        await load(path);
      });
    }
  };

  return (
    <aside className="files" aria-label="Berkas di server">
      <div className="fhead">
        <span className="lbl">SFTP</span>
        <span className="sp" />
        <button className="ib sm" onClick={() => void load(path)} aria-label="Muat ulang" title="Muat ulang">
          <ArrowClockwise size={14} aria-hidden="true" />
        </button>
        <button className="ib sm" onClick={onClose} aria-label="Tutup panel berkas" title="Tutup">
          <X size={14} aria-hidden="true" />
        </button>
      </div>

      <div className="fpath mono" title={path}>
        <button
          className="ib sm"
          onClick={() => void load(parentPath(path))}
          disabled={path === "/"}
          aria-label="Naik satu folder"
          title="Naik satu folder"
        >
          <ArrowUp size={14} aria-hidden="true" />
        </button>
        <span className="fpath-t">{path}</span>
      </div>

      <div className="fact">
        <button className="btn sm" onClick={() => { setDialogValue(""); setDialogError(""); setDialog({ kind: "mkdir" }); }}>
          <FolderPlus size={14} aria-hidden="true" />
          Folder
        </button>
        <button className="btn sm" onClick={() => void upload()} disabled={transfer !== null}>
          <UploadSimple size={14} aria-hidden="true" />
          Unggah
        </button>
      </div>

      {transfer ? (
        <div className="fprog" role="status">
          <span className="mono">{formatBytes(transferred)}</span>
          <span className="fprog-n">{transfer}</span>
        </div>
      ) : null}

      {error ? (
        <div className="ferr" role="alert">
          {error}
        </div>
      ) : null}

      {loading && entries.length === 0 ? (
        <div className="empty-s" style={{ padding: "14px 16px" }}>
          Membaca direktori...
        </div>
      ) : entries.length === 0 && !error ? (
        <div className="empty-s" style={{ padding: "14px 16px" }}>
          Folder ini kosong.
        </div>
      ) : (
        <ul className="flist">
          {entries.map((entry) => (
            <li key={entry.path} className="frow">
              <button
                className={`fname ${entry.kind === "directory" ? "dir" : ""}`}
                onClick={() => entry.kind === "directory" && void load(entry.path)}
                disabled={entry.kind !== "directory"}
                title={entry.kind === "directory" ? `Buka ${entry.name}` : entry.name}
              >
                {iconFor(entry.kind)}
                <span className="fn">{entry.name}</span>
              </button>
              <span className="fmeta mono">
                {entry.kind === "directory" ? "dir" : formatBytes(entry.size)}
              </span>
              <span className="fact-row">
                {entry.kind === "file" ? (
                  <button
                    className="ib sm"
                    onClick={() => void download(entry)}
                    disabled={transfer !== null}
                    aria-label={`Unduh ${entry.name}`}
                    title="Unduh"
                  >
                    <DownloadSimple size={13} aria-hidden="true" />
                  </button>
                ) : null}
                <button
                  className="ib sm"
                  onClick={() => {
                    setDialogValue(entry.name);
                    setDialogError("");
                    setDialog({ kind: "rename", entry });
                  }}
                  aria-label={`Ganti nama ${entry.name}`}
                  title="Ganti nama"
                >
                  <PencilSimple size={13} aria-hidden="true" />
                </button>
                <button
                  className="ib sm"
                  onClick={() => {
                    setDialogError("");
                    setDialog({ kind: "delete", entry });
                  }}
                  aria-label={`Hapus ${entry.name}`}
                  title="Hapus"
                >
                  <Trash size={13} aria-hidden="true" />
                </button>
              </span>
            </li>
          ))}
        </ul>
      )}

      <div className="ffoot mono">
        {entries.length} entri · {formatRelative(entries[0]?.modifiedAt ?? null)}
      </div>

      {dialog ? (
        <Modal
          label="Berkas"
          title={
            dialog.kind === "mkdir"
              ? "Folder baru"
              : dialog.kind === "rename"
                ? "Ganti nama"
                : dialog.kind === "overwrite"
                  ? "Timpa berkas"
                  : "Hapus"
          }
          description={
            dialog.kind === "delete"
              ? `${dialog.entry.name} akan dihapus dari server. Tindakan ini tidak bisa dibatalkan.`
              : dialog.kind === "overwrite"
                ? "Nama ini sudah ada di folder tujuan. Isinya akan diganti."
                : `Di ${path}`
          }
          width={440}
          accent={dialog.kind === "delete" || dialog.kind === "overwrite" ? "var(--flare)" : undefined}
          onClose={() => setDialog(null)}
          footer={
            <>
              <button className="btn ghost" onClick={() => setDialog(null)}>
                Batal
              </button>
              <button
                className={`btn ${dialog.kind === "delete" || dialog.kind === "overwrite" ? "danger" : "pri"}`}
                type="button"
                onClick={submitDialog}
              >
                {dialog.kind === "delete"
                  ? "Hapus"
                  : dialog.kind === "overwrite"
                    ? "Timpa"
                    : "Simpan"}
              </button>
            </>
          }
        >
          {dialog.kind === "overwrite" ? (
            <ul className="flist" style={{ maxHeight: 180, overflow: "auto" }}>
              {dialog.files.map((file) => (
                <li key={file.remote} className="frow">
                  <span className="fname">
                    <FileIcon size={15} aria-hidden="true" />
                    <span className="fn">{baseName(file.remote)}</span>
                  </span>
                </li>
              ))}
            </ul>
          ) : dialog.kind === "delete" ? null : (
            <div className="field">
              <label className="lbl" htmlFor="file-name">
                Nama
              </label>
              <input
                id="file-name"
                className="inp mono"
                value={dialogValue}
                onChange={(event) => setDialogValue(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === "Enter") submitDialog();
                }}
                spellCheck={false}
                data-autofocus
              />
            </div>
          )}
          <div style={{ minHeight: 18, color: "var(--flare)", fontSize: 12 }} role="alert">
            {dialogError}
          </div>
        </Modal>
      ) : null}
    </aside>
  );
}