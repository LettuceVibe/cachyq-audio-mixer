/** Draws one channel of a level meter as 75 lights, vertical (quiet at the
 *  bottom) or horizontal (quiet at the left). Shared by the strip meters, the
 *  mini strips' thin meters and the editor's preview, so they all look alike.
 *
 *  All geometry is in device pixels: light edges are rounded to whole pixels so
 *  the lines stay crisp, and a one-pixel gap separates them only where there is
 *  room for one (a light 3 px or more across), otherwise they touch.
 */
import { LED_COUNT, litLeds } from "./led";

export interface LedBar {
  /** The bar's rectangle. */
  x: number;
  y: number;
  w: number;
  h: number;
  vertical: boolean;
  /** Levels in dBFS: the body of the bar, the peak, and the held peak. */
  rms: number;
  peak: number;
  hold: number;
}

export interface LedLook {
  /** Lit colour of each light, quiet to loud. */
  lit: readonly string[];
  /** The same lights switched off. */
  dim: readonly string[];
  /** The held-peak light. */
  hold: string;
}

type Ctx = Pick<CanvasRenderingContext2D, "fillRect" | "fillStyle">;

export function drawLedBar(ctx: Ctx, bar: LedBar, look: LedLook): void {
  const length = bar.vertical ? bar.h : bar.w;
  const gap = length / LED_COUNT >= 3 ? 1 : 0;
  const edge = (k: number) => Math.round((k * length) / LED_COUNT);
  const body = litLeds(bar.rms);
  const peak = litLeds(bar.peak) - 1;
  const hold = litLeds(bar.hold) - 1;
  for (let i = 0; i < LED_COUNT; i++) {
    const lo = edge(i);
    const size = Math.max(1, edge(i + 1) - lo - gap);
    // The peak shows as one lit light above the body; inside it, it is already lit.
    ctx.fillStyle = i === hold ? look.hold : i < body || i === peak ? look.lit[i]! : look.dim[i]!;
    if (bar.vertical) ctx.fillRect(bar.x, bar.y + bar.h - lo - size, bar.w, size);
    else ctx.fillRect(bar.x + lo, bar.y, size, bar.h);
  }
}
