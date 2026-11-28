import { useStore, type ToastKind } from "../store";

const STYLE: Record<ToastKind, { color: string; label: string }> = {
  ok: { color: "var(--acc)", label: "OK" },
  info: { color: "var(--cyan)", label: "INFO" },
  warn: { color: "var(--amber)", label: "PERHATIAN" },
  err: { color: "var(--flare)", label: "GAGAL" },
};

export function Toasts() {
  const toasts = useStore((state) => state.toasts);
  return (
    <div className="toasts" aria-live="polite">
      {toasts.map((toast) => {
        const style = STYLE[toast.kind];
        return (
          <div key={toast.id} className="toast" style={{ ["--c" as string]: style.color }}>
            <span className="ty">{style.label}</span>
            {toast.text}
          </div>
        );
      })}
    </div>
  );
}