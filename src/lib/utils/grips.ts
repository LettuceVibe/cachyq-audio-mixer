/** The outer margin and the window's resize grips (chapter 50 §2, §5.13). The
 *  window is transparent and the mixer is drawn inset by a 6 px margin on
 *  every side. The grips cover that whole margin and nothing else, so the
 *  window resizes from anywhere along an edge and from every corner, as other
 *  desktop applications do, and no press on the visible mixer ever resizes
 *  it: L-shaped corners with 20 px arms, and each side between its corners
 *  (owner decision, 2026-11-11). An edge the desktop has tiled has no margin
 *  and no grips, so the mixer lies flush against the screen there (owner
 *  decision, 2026-11-10). Everything here is a pure function of the page's
 *  inner size in CSS px and the tiled flags, so it can be tested without a
 *  layout engine (chapter 90 P-12). The shell works out the same grips for
 *  its press handler (chapter 30 §7.20). */
import type { ResizeEdge } from "../window";

/** Width of the outer margin M while the window is not maximised, inside the shell. */
export const OUTER_MARGIN = 6;
/** Length of each arm of a corner's L, measured from the window's corner. */
export const GRIP_ARM = 20;
/** The mixer's own minimum size, and the window's (the mixer plus the margin on each side). */
export const MIXER_MIN = { width: 320, height: 240 } as const;
export const WINDOW_MIN = { width: MIXER_MIN.width + 2 * OUTER_MARGIN, height: MIXER_MIN.height + 2 * OUTER_MARGIN } as const;

export interface GripRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** The four standard double-headed resize cursors. */
export type GripCursor = "ns-resize" | "ew-resize" | "nwse-resize" | "nesw-resize";

export interface Grip {
  edge: ResizeEdge;
  /** The standard double-headed cursor for the grip's direction (owner
   *  decision, 2026-11-11; chapter 50 §5.13). */
  cursor: GripCursor;
  /** One rectangle for a side, two (the arms of the L) for a corner. */
  rects: GripRect[];
}

const rect = (x: number, y: number, width: number, height: number): GripRect => ({ x, y, width, height });

/** Which edges the desktop has tiled (chapter 30 §7.16; chapter 60 §5.3). */
export interface Tiled {
  top: boolean;
  right: boolean;
  bottom: boolean;
  left: boolean;
}
export const NOT_TILED: Readonly<Tiled> = Object.freeze({ top: false, right: false, bottom: false, left: false });
export const sameTiled = (a: Tiled, b: Tiled): boolean =>
  a.top === b.top && a.right === b.right && a.bottom === b.bottom && a.left === b.left;

/** The four margins L, T, R, B in CSS px (chapter 50 §2). */
export interface Margins {
  top: number;
  right: number;
  bottom: number;
  left: number;
}

/** The margin in force on an untiled edge: 6 px, or 0 while maximised and
 *  outside the shell (chapter 50 §2). */
export const marginFor = (maximized: boolean, inShell: boolean): number => (inShell && !maximized ? OUTER_MARGIN : 0);

/** The four margins: `marginFor` on each edge, and 0 on every tiled edge. */
export function marginsFor(maximized: boolean, inShell: boolean, tiled: Tiled = NOT_TILED): Margins {
  const m = marginFor(maximized, inShell);
  return {
    top: tiled.top ? 0 : m,
    right: tiled.right ? 0 : m,
    bottom: tiled.bottom ? 0 : m,
    left: tiled.left ? 0 : m,
  };
}

const asMargins = (m: number | Margins): Margins => (typeof m === "number" ? { top: m, right: m, bottom: m, left: m } : m);

/** The mixer area of a W × H window with margins `m` (one number for all four
 *  edges, or per edge): the rectangle from (L, T) to (W − R, H − B). */
export function mixerAreaFor(W: number, H: number, m: number | Margins): GripRect {
  const { top, right, bottom, left } = asMargins(m);
  return rect(left, top, Math.max(0, W - left - right), Math.max(0, H - top - bottom));
}

/** The mixer area of a W × H window inside the shell, maximised or not, with
 *  the tiled edges flush. */
export const mixerArea = (W: number, H: number, maximized: boolean, tiled: Tiled = NOT_TILED): GripRect =>
  mixerAreaFor(W, H, marginsFor(maximized, true, tiled));

/** The grips of a W × H window (not maximised, inside the shell), as in the
 *  table of chapter 50 §5.13. A side grip exists only while its side is not
 *  tiled, a corner only while both its sides are not (a corner touching a
 *  tiled edge goes whole). A side grip covers its side between the corners'
 *  arms; where a corner is missing because the neighbouring side is tiled, it
 *  runs to that end of the side. The corners come first: where a corner and
 *  a side would overlap, the corner wins. */
export function gripRects(W: number, H: number, tiled: Tiled = NOT_TILED): Grip[] {
  const m = OUTER_MARGIN;
  const a = GRIP_ARM;
  // Where each side grip starts and ends: an arm's length in from a corner
  // that exists, the window's edge where the neighbouring side is tiled.
  const x0 = tiled.left ? 0 : a;
  const x1 = tiled.right ? W : W - a;
  const y0 = tiled.top ? 0 : a;
  const y1 = tiled.bottom ? H : H - a;
  const lx = x1 - x0;
  const ly = y1 - y0;
  const all: Array<Grip & { needs: Array<keyof Tiled> }> = [
    { edge: "NorthWest", cursor: "nwse-resize", needs: ["top", "left"], rects: [rect(0, 0, a, m), rect(0, 0, m, a)] },
    { edge: "NorthEast", cursor: "nesw-resize", needs: ["top", "right"], rects: [rect(W - a, 0, a, m), rect(W - m, 0, m, a)] },
    { edge: "SouthWest", cursor: "nesw-resize", needs: ["bottom", "left"], rects: [rect(0, H - m, a, m), rect(0, H - a, m, a)] },
    { edge: "SouthEast", cursor: "nwse-resize", needs: ["bottom", "right"], rects: [rect(W - a, H - m, a, m), rect(W - m, H - a, m, a)] },
    { edge: "North", cursor: "ns-resize", needs: ["top"], rects: [rect(x0, 0, lx, m)] },
    { edge: "South", cursor: "ns-resize", needs: ["bottom"], rects: [rect(x0, H - m, lx, m)] },
    { edge: "West", cursor: "ew-resize", needs: ["left"], rects: [rect(0, y0, m, ly)] },
    { edge: "East", cursor: "ew-resize", needs: ["right"], rects: [rect(W - m, y0, m, ly)] },
  ];
  return all
    .filter((g) => g.needs.every((side) => !tiled[side]))
    // A side with no length left between its corners (a window of at most two
    // arms, far below the minimum) has no grip.
    .filter((g) => g.rects.every((r) => r.width > 0 && r.height > 0))
    .map(({ edge, cursor, rects }) => ({ edge, cursor, rects }));
}

/** Whether (x, y) lies in the rectangle (its right and bottom edges excluded). */
export function inRect(r: GripRect, x: number, y: number): boolean {
  return x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;
}

/** The grip a press at (x, y) would land on, or null when it lands on the
 *  mixer (the grips cover the whole margin). */
export function gripAt(grips: readonly Grip[], x: number, y: number): ResizeEdge | null {
  return grips.find((g) => g.rects.some((r) => inRect(r, x, y)))?.edge ?? null;
}

/** The size to restore at start-up from what was stored (the window's size in
 *  logical px, margin included): both dimensions must be positive, and each is
 *  raised to the window minimum. A size stored before the margin existed is a
 *  window without one and is applied the same way (chapter 50 §5.13). */
export function restoredSize(saved: unknown): { width: number; height: number } | null {
  if (typeof saved !== "object" || saved === null) return null;
  const w = Number((saved as { width?: unknown }).width);
  const h = Number((saved as { height?: unknown }).height);
  if (!(w > 0) || !(h > 0) || !Number.isFinite(w) || !Number.isFinite(h)) return null;
  return { width: Math.max(WINDOW_MIN.width, w), height: Math.max(WINDOW_MIN.height, h) };
}
