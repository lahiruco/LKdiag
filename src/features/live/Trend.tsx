import { memo, useEffect, useRef } from "react";
import { buffer } from "../../app/store.ts";

const WINDOW = 30_000;

/** The last 30 seconds as a small line. Decoration for the number beside it, so hidden from screen readers. */
export const Trend = memo(function Trend({ ch, width, height }: { ch: number | undefined; width: number; height: number }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const c = canvas.current!;
    const g = c.getContext("2d");
    if (!g || ch === undefined) return;
    const scale = window.devicePixelRatio || 1;
    c.width = width * scale;
    c.height = height * scale;
    let frame = 0;
    const draw = () => {
      frame = 0;
      g.setTransform(scale, 0, 0, scale, 0, 0);
      g.clearRect(0, 0, width, height);
      const end = buffer.now();
      const { t, v } = buffer.since(ch, end - WINDOW);
      let lo = Infinity;
      let hi = -Infinity;
      for (const x of v) if (x !== null) { lo = Math.min(lo, x); hi = Math.max(hi, x); }
      if (lo === Infinity) return;
      const y = (x: number) => (hi === lo ? height / 2 : height - 3 - ((x - lo) / (hi - lo)) * (height - 6));
      g.beginPath();
      let pen = false;
      t.forEach((at, i) => {
        const x = v[i]!;
        if (x === null) pen = false;
        else {
          const px = width - ((end - at) / WINDOW) * width;
          if (pen) g.lineTo(px, y(x));
          else g.moveTo(px, y(x));
          pen = true;
        }
      });
      g.strokeStyle = "rgb(255 255 255 / 0.72)";
      g.lineWidth = 1.5;
      g.lineJoin = "round";
      g.stroke();
    };
    const plan = () => (frame ||= requestAnimationFrame(draw));
    const stop = buffer.subscribeAll(plan);
    plan();
    return () => {
      stop();
      cancelAnimationFrame(frame);
    };
  }, [ch, width, height]);
  return <canvas ref={canvas} style={{ width, height }} aria-hidden />;
});
