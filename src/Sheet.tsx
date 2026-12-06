import { useEffect, useRef, type ReactNode } from "react";
import { Icon } from "./Icon";
export function Sheet({
  title,
  close,
  busy = false,
  children,
}: {
  title: string;
  close: () => void;
  busy?: boolean;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    ref.current?.showModal();
  }, []);
  return (
    <dialog
      ref={ref}
      onCancel={(e) => {
        e.preventDefault();
        if (!busy) close();
      }}
    >
      <div className="sheet-head">
        <h2>{title}</h2>
        <button className="icon" aria-label="Close" disabled={busy} onClick={close}>
          <Icon name="cancel" />
        </button>
      </div>
      {children}
    </dialog>
  );
}
