import { Info, Palette } from "@phosphor-icons/react";

import { THEMES, ACCENTS } from "../../theme";
import { BRIDGE, useStore } from "../../store";
import { useState } from "react";

const SECTIONS = [
  { id: "appearance", label: "Tampilan", icon: Palette },
  { id: "about", label: "Tentang", icon: Info },
] as const;

type SectionId = (typeof SECTIONS)[number]["id"];

export function SettingsView() {
  const theme = useStore((state) => state.theme);
  const accent = useStore((state) => state.accent);
  const setTheme = useStore((state) => state.setTheme);
  const setAccent = useStore((state) => state.setAccent);
  const toast = useStore((state) => state.toast);
  const [section, setSection] = useState<SectionId>("appearance");

  return (
    <div className="settings">
      <nav className="set-nav" aria-label="Bagian pengaturan">
        <div className="lbl" style={{ padding: "28px 10px 14px" }}>
          05 — Pengaturan
        </div>
        {SECTIONS.map(({ id, label, icon: Icon }) => (
          <button
            key={id}
            className="nav"
            aria-current={section === id ? "page" : undefined}
            onClick={() => setSection(id)}
          >
            <Icon size={15} aria-hidden="true" />
            {label}
          </button>
        ))}
      </nav>

      <div className="set-body">
        <div>
          <h1 className="vtitle" style={{ fontSize: 46 }}>
            {SECTIONS.find((entry) => entry.id === section)?.label}
          </h1>

          {section === "appearance" ? (
            <>
              <div className="sblock">
                <div className="lbl">Aksen</div>
                <div className="swatches">
                  {Object.entries(ACCENTS).map(([key, value]) => (
                    <button
                      key={key}
                      className="swatch"
                      aria-pressed={accent === key}
                      style={{ ["--c" as string]: value.color }}
                      onClick={() => setAccent(key)}
                    >
                      <span aria-hidden="true" />
                      {value.label}
                    </button>
                  ))}
                </div>
              </div>

              <div className="sblock">
                <div className="lbl">Tema terminal</div>
                <div className="themes">
                  {Object.entries(THEMES).map(([key, value]) => (
                    <button
                      key={key}
                      className="theme"
                      aria-pressed={theme === key}
                      onClick={() => setTheme(key)}
                    >
                      <div
                        className="tprev"
                        style={{ background: value.bg, color: value.fg }}
                        aria-hidden="true"
                      >
                        <span style={{ color: value.green }}>andi@prod</span>:
                        <span style={{ color: value.blue }}>~</span>$ ls{"\n"}
                        <span style={{ color: value.blue }}>apps</span>{"  "}
                        <span style={{ color: value.green }}>deploy.sh</span>{"  "}
                        <span style={{ color: value.yellow }}>.env</span>
                        {"\n"}
                        <span style={{ color: value.red }}>✗</span>{" "}
                        <span style={{ color: value.dim }}># 3 updates pending</span>
                      </div>
                      <div className="tn">
                        {value.label}
                        {theme === key ? <span>✓</span> : null}
                      </div>
                    </button>
                  ))}
                </div>
                <div className="srow">
                  <div>
                    <div className="t">Cakupan tema</div>
                    <div className="d">
                      Tema hanya mengubah permukaan terminal. Chrome aplikasi tetap memakai
                      identitas Lintas.
                    </div>
                  </div>
                </div>
              </div>
            </>
          ) : (
            <>
              <div className="sblock">
                <div className="srow">
                  <div>
                    <div className="t">Versi</div>
                    <div className="d">UI 0.1.0 · engine SSH M1</div>
                  </div>
                  <span className="mono" style={{ fontSize: 12, color: "var(--bone-3)" }}>
                    {BRIDGE === "tauri" ? "tauri shell" : "dev bridge (browser)"}
                  </span>
                </div>
                <div className="srow">
                  <div>
                    <div className="t">Lisensi</div>
                    <div className="d">GPL-3.0-or-later untuk klien</div>
                  </div>
                  <span className="mono" style={{ fontSize: 12, color: "var(--bone-3)" }}>
                    GPL-3.0+
                  </span>
                </div>
                <div className="srow">
                  <div>
                    <div className="t">Sumber kode</div>
                    <div className="d">github.com/angga0x3/octamius</div>
                  </div>
                  <button
                    className="btn sm"
                    onClick={() => {
                      void navigator.clipboard
                        .writeText("https://github.com/angga0x3/octamius")
                        .then(() => toast("info", "URL repositori disalin."))
                        .catch(() => toast("warn", "Clipboard tidak tersedia."));
                    }}
                  >
                    Salin URL
                  </button>
                </div>
                <div className="srow">
                  <div>
                    <div className="t">Telemetri</div>
                    <div className="d">Tidak ada. Aplikasi tidak mengirim data apa pun.</div>
                  </div>
                  <span className="lbl" style={{ color: "var(--acc)" }}>
                    nonaktif permanen
                  </span>
                </div>
              </div>

              <div className="sblock">
                <div className="lbl">Komponen</div>
                <div className="dl">
                  <span className="k">russh</span>
                  <span className="lead" />
                  <span className="v">0.65 · ring backend</span>
                </div>
                <div className="dl">
                  <span className="k">Argon2id</span>
                  <span className="lead" />
                  <span className="v">m=64 MiB · t=3 · p=4</span>
                </div>
                <div className="dl">
                  <span className="k">XChaCha20-Poly1305</span>
                  <span className="lead" />
                  <span className="v">nonce 24 byte per seal</span>
                </div>
                <div className="dl">
                  <span className="k">SQLite</span>
                  <span className="lead" />
                  <span className="v">WAL · foreign_keys · busy_timeout 5s</span>
                </div>
              </div>
            </>
          )}
        </div>
      </div>
    </div>
  );
}