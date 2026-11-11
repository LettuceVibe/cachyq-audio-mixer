/** Draws one channel of a level meter as a column (quiet at the bottom) or a
 *  row (quiet at the left) of equal blocks. Shared by the strip meters, the
 *  mini strips' thin meters and the editor's preview, so they all look alike.
 *
 *  All geometry is in device pixels. Every block has the same whole-pixel
 *  size and the same whole-pixel gap, at any length (owner request,
 *  2026-11-11): a long meter shows all 75 lights; a short one shows fewer,
 *  larger blocks, each standing for the lights it covers, so the blocks never
 *  come out uneven and never run together.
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

/** The smallest block-and-gap a meter is drawn with: a 2 px block, a 1 px gap. */
export const MIN_PITCH = 3;

export interface LedGrid {
  /** How many blocks are drawn (1 to 75). */
  count: number;
  /** Block plus gap, the block alone and the gap, in whole device px. */
  pitch: number;
  block: number;
  gap: number;
  /** Where the first block starts: what is left over is shared between the two ends. */
  start: number;
}

/** The blocks of a meter `length` device px long: as many as fit at
 *  `MIN_PITCH` or more, 75 at most; all of one size, a quarter of the pitch
 *  (at least 1 px) left as the gap. */
export function ledGrid(length: number): LedGrid {
  const len = Math.max(0, Math.floor(length));
  const count = Math.max(1, Math.min(LED_COUNT, Math.floor((len + 1) / MIN_PITCH)));
  if (len < MIN_PITCH) return { count: 1, pitch: Math.max(1, len), block: Math.max(1, len), gap: 0, start: 0 };
  // The last block needs no gap after it.
  const pitch = Math.floor((len + 1) / count);
  const gap = Math.max(1, Math.round(pitch / 4));
  const block = pitch - gap;
  const used = count * pitch - gap;
  return { count, pitch, block, gap, start: Math.floor((len - used) / 2) };
}

/** The lights block `i` of `count` stands for: from `lo` up to, not including, `hi`. */
export function blockLeds(i: number, count: number): { lo: number; hi: number } {
  return { lo: Math.floor((i * LED_COUNT) / count), hi: Math.max(Math.floor((i * LED_COUNT) / count) + 1, Math.floor(((i + 1) * LED_COUNT) / count)) };
}

export function drawLedBar(ctx: Ctx, bar: LedBar, look: LedLook): void {
  const length = bar.vertical ? bar.h : bar.w;
  const grid = ledGrid(length);
  const body = litLeds(bar.rms);
  const peak = litLeds(bar.peak) - 1;
  const hold = litLeds(bar.hold) - 1;
  for (let i = 0; i < grid.count; i++) {
    const { lo, hi } = blockLeds(i, grid.count);
    const has = (led: number) => led >= lo && led < hi;
    // A block takes the colour of its loudest light. It is lit as soon as the
    // level reaches its first light; the peak shows as one lit block above
    // the body, and the held peak in its own colour.
    const top = hi - 1;
    ctx.fillStyle = has(hold) ? look.hold : lo < body || has(peak) ? look.lit[top]! : look.dim[top]!;
    const at = grid.start + i * grid.pitch;
    if (bar.vertical) ctx.fillRect(bar.x, bar.y + bar.h - at - grid.block, bar.w, grid.block);
    else ctx.fillRect(bar.x + at, bar.y, grid.block, bar.h);
  }
}
