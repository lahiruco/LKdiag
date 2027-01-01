import { type ButtonHTMLAttributes, type InputHTMLAttributes, type ReactNode, type Ref, useEffect, useId, useRef } from "react";
import type { AppError } from "../features/live-data/api.ts";
import type { StatusView } from "../features/live/status.ts";
import css from "./ui.module.css";

const join = (...names: (string | false | undefined)[]) => names.filter(Boolean).join(" ");

interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  primary?: boolean;
  /** An icon only. Then `aria-label` is needed. */
  icon?: boolean;
}

export function Button({ primary, icon, className, ...rest }: ButtonProps) {
  return <button type="button" className={join(css.button, primary && css.primary, icon && css.icon, className)} {...rest} />;
}

export function Status({ tone, word }: StatusView) {
  return <span className={join(css.status, css[tone])}>{word}</span>;
}

export function Field({ className, ...rest }: InputHTMLAttributes<HTMLInputElement> & { ref?: Ref<HTMLInputElement> }) {
  return <input className={join(css.field, className)} {...rest} />;
}

export function Segments<T extends string>(p: {
  label: string;
  value: T;
  options: readonly (readonly [T, string])[];
  onChange: (v: T) => void;
}) {
  return (
    <div role="group" aria-label={p.label} className={css.segments}>
      {p.options.map(([value, text]) => (
        <button key={value} type="button" aria-pressed={value === p.value} onClick={() => p.onChange(value)}>
          {text}
        </button>
      ))}
    </div>
  );
}

export function Check(p: { checked: boolean; onChange: (on: boolean) => void; children: ReactNode; hint?: ReactNode; disabled?: boolean }) {
  return (
    <label className={css.check}>
      <input type="checkbox" checked={p.checked} disabled={p.disabled} onChange={(e) => p.onChange(e.target.checked)} />
      <span>
        {p.children}
        {p.hint && <small>{p.hint}</small>}
      </span>
    </label>
  );
}

/** An empty, loading or error state: what happened, and what to do next. */
export function Message(p: { title: string; children?: ReactNode; action?: ReactNode; alert?: boolean }) {
  return (
    <div className={css.message} role={p.alert ? "alert" : "status"}>
      <h2>{p.title}</h2>
      {p.children && <p>{p.children}</p>}
      {p.action}
    </div>
  );
}

export function Failed({ what, error, again }: { what: string; error: AppError; again: () => void }) {
  return (
    <Message alert title={what} action={<Button onClick={again}>Try again</Button>}>
      {error.message}
    </Message>
  );
}

/** One line above the work area. */
export function Bar(p: { alert?: boolean; children: ReactNode; action?: ReactNode }) {
  return (
    <div className={join(css.bar, p.alert && css.barAlert)} role={p.alert ? "alert" : "status"}>
      <p>{p.children}</p>
      {p.action}
    </div>
  );
}

export function Dialog(p: { title: string; onClose: () => void; children: ReactNode; actions?: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  const title = useId();
  const close = useRef(p.onClose);
  close.current = p.onClose;
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    const inside = () => [...box.current!.querySelectorAll<HTMLElement>("button, input, select, a[href]")].filter((e) => !e.hasAttribute("disabled"));
    inside()[0]?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") close.current();
      if (e.key !== "Tab") return;
      const all = inside();
      const edge = e.shiftKey ? all[0] : all.at(-1);
      if (document.activeElement === edge) {
        e.preventDefault();
        (e.shiftKey ? all.at(-1) : all[0])?.focus();
      }
    };
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("keydown", onKey);
      before?.focus();
    };
  }, []);
  return (
    <div className={css.shade} onMouseDown={(e) => e.target === e.currentTarget && p.onClose()}>
      <div ref={box} role="dialog" aria-modal="true" aria-labelledby={title} className={css.dialog}>
        <h2 id={title}>{p.title}</h2>
        {p.children}
        <div className={css.actions}>{p.actions ?? <Button onClick={p.onClose}>Close</Button>}</div>
      </div>
    </div>
  );
}
