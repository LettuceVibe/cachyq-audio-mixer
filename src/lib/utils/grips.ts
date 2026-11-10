/** Where the window's resize grips lie (chapter 50 §5.13): a 3 px band at the
 *  outer edge, L-shaped at the corners with 16 px arms, and over the middle
 *  third of each side (never shorter than 48 px). Everything else near the
 *  edge belongs to the content. A pure function of the page's inner size in
 *  CSS px, so it can be tested without a layout engine (chapter 90 P-12). */
import type { ResizeEdge } from "../window";

/** Thickness of the band the grips lie in. */
export const GRIP_BAND = 3;
/** Length of each arm of a corner's L, measured from the corner. */
export const GRIP_ARM = 16;
/** The shortest a side grip may be. */
export const GRIP_SIDE_MIN = 48;

export interface GripRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface Grip {
  edge: ResizeEdge;
  cursor: "ns-resize" | "ew-resize" | "nwse-resize" | "nesw-resize";
  /** One rectangle for a side, two (the arms of the L) for a corner. */
  rects: GripRect[];
}

const rect = (x: number, y: number, width: number, height: number): GripRect => ({ x, y, width, height });

/** The eight grips of a W × H window, as in the table of chapter 50 §5.13. */
export function gripRects(W: number, H: number): Grip[] {
  const t = GRIP_BAND;
  const a = GRIP_ARM;
  const lx = Math.max(GRIP_SIDE_MIN, W / 3);
  const ly = Math.max(GRIP_SIDE_MIN, H / 3);
  return [
    { edge: "North", cursor: "ns-resize", rects: [rect((W - lx) / 2, 0, lx, t)] },
    { edge: "South", cursor: "ns-resize", rects: [rect((W - lx) / 2, H - t, lx, t)] },
    { edge: "West", cursor: "ew-resize", rects: [rect(0, (H - ly) / 2, t, ly)] },
    { edge: "East", cursor: "ew-resize", rects: [rect(W - t, (H - ly) / 2, t, ly)] },
    { edge: "NorthWest", cursor: "nwse-resize", rects: [rect(0, 0, a, t), rect(0, 0, t, a)] },
    { edge: "NorthEast", cursor: "nesw-resize", rects: [rect(W - a, 0, a, t), rect(W - t, 0, t, a)] },
    { edge: "SouthWest", cursor: "nesw-resize", rects: [rect(0, H - t, a, t), rect(0, H - a, t, a)] },
    { edge: "SouthEast", cursor: "nwse-resize", rects: [rect(W - a, H - t, a, t), rect(W - t, H - a, t, a)] },
  ];
}

/** Whether (x, y) lies in the rectangle (its right and bottom edges excluded). */
export function inRect(r: GripRect, x: number, y: number): boolean {
  return x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;
}

/** The grip a press at (x, y) would land on, or null when it belongs to the content. */
export function gripAt(grips: readonly Grip[], x: number, y: number): ResizeEdge | null {
  return grips.find((g) => g.rects.some((r) => inRect(r, x, y)))?.edge ?? null;
}
