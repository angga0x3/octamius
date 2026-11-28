import { useState } from "react";

import { Modal } from "../../components/Modal";
import { groupCode } from "../../lib/format";
import { useStore } from "../../store";

const COLORS = [
  "#ff5b24",
  "#ffb224",
  "#d4ff3a",
  "#59d8ff",
  "#b59cff",
  "#ff7aa8",
  "#5ee0d4",
  "#ece8dc",
];

export function LineForm() {
  const setLineForm = useStore((state) => state.setLineForm);
  const createGroup = useStore((state) => state.createGroup);
  const groups = useStore((state) => state.groups);
  const [name, setName] = useState("");
  const [code, setCode] = useState("");
  const [color, setColor] = useState(COLORS[1]!);
  const [error, setError] = useState("");

  const submit = (event?: { preventDefault: () => void }) => {
    event?.preventDefault();
    const trimmed = name.trim();
    if (trimmed.length === 0) {
      setError("Nama line wajib diisi.");
      return;
    }
    if (groups.some((group) => group.name.toLowerCase() === trimmed.toLowerCase())) {
      setError("Sudah ada line dengan nama itu.");
      return;
    }
    void createGroup({
      name: trimmed,
      code: code.trim().slice(0, 2).toUpperCase() || groupCode(trimmed),
      color,
    });
  };

  return (
    <Modal
      label="Line"
      title="Line baru"
      description="Line adalah grup host. Warna dan kodenya dipakai di peta rute."
      width={440}
      onClose={() => setLineForm(false)}
      footer={
        <>
          <button className="btn ghost" onClick={() => setLineForm(false)}>
            Batal
          </button>
          <button className="btn pri" type="button" onClick={() => submit()}>
            Buat line
          </button>
        </>
      }
    >
      <form onSubmit={submit} style={{ display: "contents" }}>
        <div className="grid2" style={{ gridTemplateColumns: "1fr 90px" }}>
          <div className="field">
            <label className="lbl" htmlFor="line-name">
              Nama
            </label>
            <input
              id="line-name"
              className="inp"
              value={name}
              onChange={(event) => setName(event.target.value)}
              placeholder="Client Acme"
              data-autofocus
            />
          </div>
          <div className="field">
            <label className="lbl" htmlFor="line-code">
              Kode
            </label>
            <input
              id="line-code"
              className="inp mono"
              value={code}
              maxLength={2}
              onChange={(event) => setCode(event.target.value)}
              placeholder={groupCode(name)}
            />
          </div>
        </div>

        <div className="field">
          <span className="lbl">Warna</span>
          <div style={{ display: "flex", gap: 8 }} role="group" aria-label="Warna line">
            {COLORS.map((value) => (
              <button
                key={value}
                type="button"
                aria-label={`Warna ${value}`}
                aria-pressed={color === value}
                onClick={() => setColor(value)}
                style={{
                  width: 30,
                  height: 30,
                  borderRadius: 8,
                  background: value,
                  outline: color === value ? "2px solid var(--bone)" : "none",
                  outlineOffset: 2,
                }}
              />
            ))}
          </div>
        </div>

        <div style={{ minHeight: 18, color: "var(--flare)", fontSize: 12 }} role="alert">
          {error}
        </div>
      </form>
    </Modal>
  );
}