// Small pieces used across the window.

import { signal } from "@preact/signals";
import type { ButtonHTMLAttributes, ComponentChildren } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";

import { errorText } from "../api";
import { showToast, toast } from "../store";
import { Check, Copy, X } from "./icons";

type ButtonProps = Omit<ButtonHTMLAttributes<HTMLButtonElement>, "type"> & {
  kind?: "primary" | "secondary" | "ghost" | "danger";
  small?: boolean;
  type?: "button" | "submit";
};

export function Button({ kind = "secondary", small, class: cls, type = "button", ...rest }: ButtonProps) {
  return <button type={type} class={`btn btn-${kind} ${small ? "btn-small" : ""} ${cls ?? ""}`} {...rest} />;
}

export function IconButton({ label, class: cls, ...rest }: ButtonHTMLAttributes<HTMLButtonElement> & { label: string }) {
  return <button type="button" class={`icon-btn ${cls ?? ""}`} aria-label={label} title={label} {...rest} />;
}

/** Puts text on the clipboard; older system web views without the clipboard API copy a selection. */
export async function copyText(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
    return;
  } catch {
    // Falls through to copying a selection.
  }
  const area = document.createElement("textarea");
  area.value = text;
  area.setAttribute("readonly", "");
  area.style.position = "fixed";
  area.style.opacity = "0";
  document.body.appendChild(area);
  area.select();
  const ok = document.execCommand("copy");
  area.remove();
  if (!ok) throw new Error("Couldn't copy to the clipboard.");
}

/** Copies text, and shows a check for a moment once it's copied. */
export function CopyButton({ text, label = "Copy" }: { text: string; label?: string }) {
  const [done, setDone] = useState(false);
  useEffect(() => {
    if (!done) return;
    const t = setTimeout(() => setDone(false), 1500);
    return () => clearTimeout(t);
  }, [done]);
  const copy = () => copyText(text).then(() => setDone(true), (e) => showToast(errorText(e), true));
  return (
    <IconButton label={done ? "Copied" : label} class={`copy-btn ${done ? "on" : ""}`} onClick={copy}>
      {done ? <Check size={15} /> : <Copy size={15} />}
    </IconButton>
  );
}

export function Spinner({ size = 14 }: { size?: number }) {
  // Preact 11 leaves bare numbers in styles alone, so the unit has to be written out.
  return <span class="spinner" style={{ width: `${size}px`, height: `${size}px` }} aria-hidden="true" />;
}

export function Toggle({ checked, onChange, label, disabled }: { checked: boolean; onChange: (v: boolean) => void; label: string; disabled?: boolean }) {
  return (
    <label class={`toggle ${disabled ? "disabled" : ""}`}>
      <input type="checkbox" checked={checked} disabled={disabled} onChange={(e) => onChange(e.currentTarget.checked)} />
      <span class="toggle-track" aria-hidden="true">
        <span class="toggle-thumb" />
      </span>
      <span class="toggle-label">{label}</span>
    </label>
  );
}

export function Segmented<T extends string>({
  value,
  options,
  onChange,
  label,
}: {
  value: T;
  options: { value: T; label: string }[];
  onChange: (v: T) => void;
  label: string;
}) {
  return (
    <div class="segmented" role="radiogroup" aria-label={label}>
      {options.map((o) => (
        <button
          type="button"
          role="radio"
          aria-checked={o.value === value}
          class={o.value === value ? "on" : ""}
          onClick={() => onChange(o.value)}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}

export function Modal({ title, onClose, children, wide }: { title: string; onClose: () => void; children: ComponentChildren; wide?: boolean }) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    ref.current?.querySelector<HTMLElement>("input, textarea, button.btn-primary")?.focus();
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  return (
    <div class="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div class={`modal ${wide ? "modal-wide" : ""}`} role="dialog" aria-modal="true" aria-label={title} ref={ref}>
        <div class="modal-head">
          <h2>{title}</h2>
          <IconButton label="Close" onClick={onClose}>
            <X />
          </IconButton>
        </div>
        {children}
      </div>
    </div>
  );
}

interface ConfirmRequest {
  title: string;
  body: string;
  confirm: string;
  danger?: boolean;
  resolve: (ok: boolean) => void;
}

const confirmRequest = signal<ConfirmRequest | null>(null);

/** Asks the person to confirm, in the window. */
export function confirm(title: string, body: string, confirmLabel: string, danger = false): Promise<boolean> {
  return new Promise((resolve) => {
    confirmRequest.value = { title, body, confirm: confirmLabel, danger, resolve };
  });
}

export function ConfirmHost() {
  const r = confirmRequest.value;
  if (!r) return null;
  const done = (ok: boolean) => {
    confirmRequest.value = null;
    r.resolve(ok);
  };
  return (
    <Modal title={r.title} onClose={() => done(false)}>
      <p class="modal-body">{r.body}</p>
      <div class="modal-actions">
        <Button kind="ghost" onClick={() => done(false)}>
          Cancel
        </Button>
        <Button kind={r.danger ? "danger" : "primary"} class="btn-primary" onClick={() => done(true)}>
          {r.confirm}
        </Button>
      </div>
    </Modal>
  );
}

export function Toast() {
  const t = toast.value;
  if (!t) return null;
  return (
    <div class={`toast ${t.error ? "toast-error" : ""}`} role="status" onClick={() => (toast.value = null)}>
      {t.text}
    </div>
  );
}
