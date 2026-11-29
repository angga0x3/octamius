import { IpcError } from "./ipc";

/** The dialog switches on the code, so wording can change without breaking it. */
export function keyImportError(error: unknown): string {
  if (error instanceof IpcError) {
    if (error.code === "passphrase_required") return "Kunci ini terkunci passphrase. Isi dulu.";
    if (error.code === "bad_passphrase") return "Passphrase tidak cocok.";
    if (error.code === "bad_key") return "Berkas itu tidak terbaca sebagai kunci SSH.";
    return error.message;
  }
  if (error instanceof Error) return error.message;
  return "impor gagal";
}
