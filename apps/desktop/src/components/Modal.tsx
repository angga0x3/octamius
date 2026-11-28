import { useEffect, useRef, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { X } from "@phosphor-icons/react";

interface ModalProps {
  label: string;
  title: string;
  description?: ReactNode;
  width?: number;
  accent?: string;
  footer?: ReactNode;
  children: ReactNode;
  onClose: () => void;
}

export function Modal({
  label,
  title,
  description,
  width = 520,
  accent,
  footer,
  children,
  onClose,
}: ModalProps) {
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        onClose();
      }
    };
    document.addEventListener("keydown", onKey, true);
    const target = ref.current?.querySelector<HTMLElement>(
      "[data-autofocus], input:not([type=checkbox]), textarea, select",
    );
    target?.focus();
    return () => document.removeEventListener("keydown", onKey, true);
  }, [onClose]);

  return createPortal(
    <div
      className="overlay"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        ref={ref}
        className="modal ticks"
        role="dialog"
        aria-modal="true"
        aria-label={title}
        style={{ width }}
      >
        <div className="mhead">
          <div style={{ flex: 1 }}>
            <div className="lbl" style={accent ? { color: accent } : undefined}>
              {label}
            </div>
            <h3>{title}</h3>
            {description ? <p>{description}</p> : null}
          </div>
          <button className="ib" onClick={onClose} aria-label="Tutup dialog">
            <X size={16} aria-hidden="true" />
          </button>
        </div>
        <div className="mbody">{children}</div>
        {footer ? <div className="mfoot">{footer}</div> : null}
      </div>
    </div>,
    document.body,
  );
}