import { useEffect, useRef, type ReactNode } from "react";
import { Icon } from "./Icon";
export function Sheet({
  title,
  close,
  children,
}: {
  title: string;
  close: () => void;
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
        close();
      }}
    >
      <div className="sheet-head">
        <h2>{title}</h2>
        <button className="icon" aria-label="Close" onClick={close}>
          <Icon name="cancel" />
        </button>
      </div>
      {children}
    </dialog>
  );
}
