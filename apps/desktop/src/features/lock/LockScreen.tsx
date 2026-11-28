import { useEffect, useState } from "react";
import { ArrowRight, Eye, EyeSlash, LockSimple, ShieldCheck, Fingerprint } from "@phosphor-icons/react";

import { Modal } from "../../components/Modal";
import { useStore } from "../../store";

function RouteArt() {
  // One map, drawn once. The static layer keeps the panel from looking empty
  // while the animated copy traces the routes on top.
  const routes = [
    { d: "M78 408 C176 408 176 132 250 132 H720", color: "var(--flare)", delay: 0 },
    { d: "M78 414 C190 414 190 250 262 250 H720", color: "var(--acc)", delay: 0.1 },
    { d: "M78 426 C190 426 190 588 262 588 H720", color: "var(--cyan)", delay: 0.2 },
    { d: "M78 432 C176 432 176 700 250 700 H720", color: "var(--violet)", delay: 0.3 },
    { d: "M420 132 V66 H640", color: "var(--flare)", delay: 0.42 },
  ];
  const stations: Array<[number, number, string]> = [
    [250, 132, "bastion"],
    [430, 132, ""],
    [610, 132, "prod-web-01"],
    [262, 250, "staging-api"],
    [440, 250, ""],
    [620, 250, "prod-db-01"],
    [262, 588, ""],
    [440, 588, "vps-sgp"],
    [610, 588, ""],
    [250, 700, "mikrotik"],
    [490, 700, "pi"],
  ];

  return (
    <svg viewBox="0 0 760 840" preserveAspectRatio="xMidYMid slice" aria-hidden="true">
      {routes.map((route) => (
        <path
          key={`ghost-${route.d}`}
          d={route.d}
          fill="none"
          stroke={route.color}
          strokeWidth="2"
          strokeLinecap="round"
          strokeLinejoin="round"
          opacity="0.16"
        />
      ))}
      {routes.map((route) => (
        <path
          key={route.d}
          className="lp"
          d={route.d}
          style={{ stroke: route.color, animationDelay: `${route.delay}s` }}
        />
      ))}
      {stations.map(([x, y, label]) => (
        <g key={`${x}-${y}`} className="ls" style={{ animationDelay: `${0.15 + x / 5000}s` }}>
          <circle cx={x} cy={y} r={7} />
          {label ? (
            <text x={x + 13} y={y - 11}>
              {label}
            </text>
          ) : null}
        </g>
      ))}
      <g className="ls" style={{ animationDelay: "0.2s" }}>
        <rect x={42} y={402} width={36} height={36} rx={8} fill="var(--bone)" />
        <path
          d="M52 425 h5 l5 -10 h6"
          fill="none"
          stroke="var(--ink-0)"
          strokeWidth="2.4"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      </g>
    </svg>
  );
}

export function LockScreen() {
  const status = useStore((state) => state.status);
  const busy = useStore((state) => state.busy);
  const unlock = useStore((state) => state.unlock);
  const createVault = useStore((state) => state.createVault);
  const [password, setPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  const [visible, setVisible] = useState(false);
  const [error, setError] = useState("");
  const [shake, setShake] = useState(false);
  const [recovery, setRecovery] = useState<string | null>(null);
  const [acknowledged, setAcknowledged] = useState(false);

  const creating = status === "uninitialised";

  useEffect(() => {
    document.getElementById("master")?.focus();
  }, []);

  const fail = (text: string) => {
    setError(text);
    setShake(true);
    setTimeout(() => setShake(false), 420);
  };

  const submit = async (event: React.FormEvent) => {
    event.preventDefault();
    setError("");
    if (creating) {
      if (password.length < 12) {
        fail("Minimal 12 karakter. Password ini satu-satunya kunci ke data Anda.");
        return;
      }
      if (password !== confirm) {
        fail("Konfirmasi tidak sama.");
        return;
      }
      try {
        const phrase = await createVault(password);
        setPassword("");
        setConfirm("");
        setRecovery(phrase);
      } catch (err) {
        fail(err instanceof Error ? err.message : "vault gagal dibuat");
      }
      return;
    }
    if (password.length === 0) {
      fail("Master password wajib diisi.");
      return;
    }
    try {
      await unlock(password);
      setPassword("");
    } catch {
      // Deliberately identical for every failure: no oracle on what went wrong.
      fail("Master password salah.");
    }
  };

  return (
    <>
      <div className="lock">
        <div className="lock-art">
          <RouteArt />
          <div className="lock-fade" />
          <div className="lock-top mono">
            <span>LINTAS / 0.1.0 / WINDOWS</span>
            <span>{new Date().toLocaleDateString("id-ID", { day: "numeric", month: "long" })}</span>
          </div>
          <div style={{ position: "relative" }}>
            <div className="lbl" style={{ marginBottom: 16 }}>
              Open source SSH client
            </div>
            <h1>
              lintas<i>.</i>
            </h1>
            <p className="lock-tag">
              Satu terminal untuk setiap rute: SSH, SFTP, dan tunnel. Tanpa paywall, tanpa
              telemetri.
            </p>
          </div>
        </div>

        <div className="lock-form">
          <div className={`${shake ? "shake" : ""}`}>
            <div className="lbl">
              <LockSimple size={12} aria-hidden="true" />
              {creating ? "Vault baru" : "Vault terkunci"}
            </div>
            <h2 className="serif lock-h">
              {creating ? (
                <>
                  Buat <em>master password.</em>
                </>
              ) : (
                <>
                  Selamat datang kembali, <em>Andi.</em>
                </>
              )}
            </h2>

            <form onSubmit={submit} noValidate>
              <label className="lbl" htmlFor="master" style={{ margin: "36px 0 8px" }}>
                Master password
              </label>
              <div className="uline">
                <input
                  id="master"
                  type={visible ? "text" : "password"}
                  autoComplete={creating ? "new-password" : "current-password"}
                  placeholder="••••••••••"
                  value={password}
                  onChange={(event) => setPassword(event.target.value)}
                  data-autofocus
                />
                <button
                  type="button"
                  className="ib"
                  aria-label={visible ? "Sembunyikan password" : "Tampilkan password"}
                  onClick={() => setVisible((value) => !value)}
                >
                  {visible ? <EyeSlash size={16} aria-hidden="true" /> : <Eye size={16} aria-hidden="true" />}
                </button>
              </div>

              {creating ? (
                <div style={{ marginTop: 18 }}>
                  <label className="lbl" htmlFor="confirm">
                    Ulangi password
                  </label>
                  <div className="uline" style={{ marginTop: 8 }}>
                    <input
                      id="confirm"
                      type={visible ? "text" : "password"}
                      autoComplete="new-password"
                      placeholder="••••••••••"
                      value={confirm}
                      onChange={(event) => setConfirm(event.target.value)}
                    />
                  </div>
                </div>
              ) : null}

              <div className="lerr" role="alert">
                {error}
              </div>

              <button
                type="submit"
                className="btn pri lg"
                style={{ width: "100%", marginTop: 14, justifyContent: "space-between" }}
                disabled={busy}
              >
                <span>{creating ? "Buat vault" : "Buka vault"}</span>
                {busy ? <span className="spin" /> : <ArrowRight size={16} aria-hidden="true" />}
              </button>
            </form>

            <button
              className="btn lg ghost"
              style={{ width: "100%", marginTop: 10, justifyContent: "space-between" }}
              disabled
              title="Windows Hello menyusul di M2: butuh interop Win32 (IUserConsentVerifierInterop)"
            >
              <span style={{ display: "flex", alignItems: "center", gap: 8 }}>
                <Fingerprint size={18} aria-hidden="true" />
                Windows Hello
              </span>
              <span className="kbd">M2</span>
            </button>

            <div className="lock-spec">
              <div>
                <span>KDF</span>
                <span>Argon2id · m=64MiB t=3 p=4</span>
              </div>
              <div>
                <span>Cipher</span>
                <span>XChaCha20-Poly1305 · AAD per kolom</span>
              </div>
              <div>
                <span>Lokasi</span>
                <span>%APPDATA%\Lintas\lintas.db</span>
              </div>
            </div>
          </div>
        </div>
      </div>

      {recovery ? (
        <Modal
          label="Vault dibuat"
          title="Simpan recovery key ini."
          description="Ini satu-satunya cara membuka vault jika master password hilang. Lintas tidak dapat memulihkannya untuk Anda."
          width={560}
          footer={
            <>
              <button
                className="btn ghost"
                onClick={() => {
                  void navigator.clipboard.writeText(recovery).catch(() => {});
                }}
              >
                Salin
              </button>
              <span className="sp" />
              <button
                className="btn pri"
                disabled={!acknowledged}
                onClick={() => setRecovery(null)}
              >
                <ShieldCheck size={15} aria-hidden="true" />
                Selesai
              </button>
            </>
          }
          onClose={() => setRecovery(null)}
        >
          <pre
            className="code mono"
            style={{ margin: 0, fontSize: 13, letterSpacing: "0.06em", userSelect: "text" }}
          >
            {recovery}
          </pre>
          <label className="note" style={{ cursor: "pointer" }}>
            <input
              type="checkbox"
              checked={acknowledged}
              onChange={(event) => setAcknowledged(event.target.checked)}
              style={{ accentColor: "var(--acc)" }}
            />
            Saya sudah menyimpan recovery key di tempat aman.
          </label>
        </Modal>
      ) : null}
    </>
  );
}