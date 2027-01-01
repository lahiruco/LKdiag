/** Numbers for the screen. Values are shown as decoded, rounded only for reading. */

/** Digits after the point that this value needs, at most what its size leaves room for. */
export function decimalsFor(v: number): number {
  const size = Math.abs(v);
  const most = size >= 1000 ? 0 : size >= 100 ? 1 : size >= 1 ? 2 : 3;
  for (let d = 0; d < most; d++) {
    if (Math.abs(Number(v.toFixed(d)) - v) < 0.5 * 10 ** -(most + 1)) return d;
  }
  return most;
}

const formats = new Map<number, Intl.NumberFormat>();

/** `decimals` is fixed per signal, so that a live value does not jump sideways. */
export function formatNumber(v: number, decimals = decimalsFor(v)): string {
  let f = formats.get(decimals);
  if (!f) {
    f = new Intl.NumberFormat("en", { minimumFractionDigits: decimals, maximumFractionDigits: decimals });
    formats.set(decimals, f);
  }
  const text = f.format(v);
  return /^-0(\.0*)?$/.test(text) ? text.slice(1) : text.replace("-", "\u2212");
}

export function formatRate(hz: number): string {
  if (hz <= 0) return "No updates";
  if (hz >= 0.95) return `${hz.toFixed(1)} per s`;
  const every = 1 / hz;
  return every < 90 ? `Every ${Math.round(every)} s` : `Every ${Math.round(every / 60)} min`;
}

export function formatDuration(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  const two = (n: number) => String(n).padStart(2, "0");
  const h = Math.floor(s / 3600);
  return h > 0 ? `${h}:${two(Math.floor(s / 60) % 60)}:${two(s % 60)}` : `${Math.floor(s / 60)}:${two(s % 60)}`;
}

/** 7E0 → 7E8, service 22, F40C. */
export function requestText(s: {
  sendId: string;
  replyId: string | null;
  extAddr: string | null;
  service: string;
  identifier: string;
}): string {
  const ext = s.extAddr ? ` (${s.extAddr})` : "";
  return `${s.sendId}${ext}, service ${s.service}, ${s.identifier}`;
}
