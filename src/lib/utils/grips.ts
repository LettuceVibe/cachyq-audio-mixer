/** The outer margin and where the window's resize grips lie (chapter 50 §2,
 *  §5.13). The window is transparent and the mixer is drawn inset by a 2 px
 *  margin on every side; the grips lie in that margin and nowhere else, so no
 *  press on the visible mixer ever resizes the window: L-shaped corners with
 *  10 px arms and the middle 20 % of each side (owner decision, 2026-11-11).
 *  The rest of the margin is a dead zone. An edge the desktop has tiled has
 *  no margin and no grips, so the mixer lies flush against the screen there
 *  (owner decision, 2026-11-10). Everything here is a pure function of the
 *  page's inner size in CSS px and the tiled flags, so it can be tested
 *  without a layout engine (chapter 90 P-12). */
import type { ResizeEdge } from "../window";

/** Width of the outer margin M while the window is not maximised, inside the shell. */
export const OUTER_MARGIN = 2;
/** Length of each arm of a corner's L, measured from the window's corner. */
export const GRIP_ARM = 10;
/** The share of its side a side grip covers, centred. No floor (it could not bind). */
export const GRIP_SIDE_SHARE = 0.2;
/** The mixer's own minimum size, and the window's (the mixer plus the margin on each side). */
export const MIXER_MIN = { width: 320, height: 240 } as const;
export const WINDOW_MIN = { width: MIXER_MIN.width + 2 * OUTER_MARGIN, height: MIXER_MIN.height + 2 * OUTER_MARGIN } as const;

export interface GripRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** The eight single-direction resize cursors; the double-headed ones are not admitted. */
export type GripCursor = "n-resize" | "s-resize" | "e-resize" | "w-resize" | "ne-resize" | "nw-resize" | "se-resize" | "sw-resize";

export interface Grip {
  edge: ResizeEdge;
  /** The single-direction cursor whose arrow points into the window, towards
   *  the mixer (owner decision, 2026-11-10; chapter 50 §5.13). The names are
   *  those of the *opposite* edge: themes draw each one as an arrow pointing at
   *  the edge it names, so the top grip takes `s-resize`. The resize itself
   *  still starts from the grip's own `edge`. */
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

/** The margin in force on an untiled edge: 2 px, or 0 while maximised and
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
 *  tiled edge goes whole). The corners come first: in a window too small for
 *  the minimum, where a corner and a side overlap, the corner wins. */
export function gripRects(W: number, H: number, tiled: Tiled = NOT_TILED): Grip[] {
  const m = OUTER_MARGIN;
  const a = GRIP_ARM;
  const lx = W * GRIP_SIDE_SHARE;
  const ly = H * GRIP_SIDE_SHARE;
  const all: Array<Grip & { needs: Array<keyof Tiled> }> = [
    { edge: "NorthWest", cursor: "se-resize", needs: ["top", "left"], rects: [rect(0, 0, a, m), rect(0, 0, m, a)] },
    { edge: "NorthEast", cursor: "sw-resize", needs: ["top", "right"], rects: [rect(W - a, 0, a, m), rect(W - m, 0, m, a)] },
    { edge: "SouthWest", cursor: "ne-resize", needs: ["bottom", "left"], rects: [rect(0, H - m, a, m), rect(0, H - a, m, a)] },
    { edge: "SouthEast", cursor: "nw-resize", needs: ["bottom", "right"], rects: [rect(W - a, H - m, a, m), rect(W - m, H - a, m, a)] },
    { edge: "North", cursor: "s-resize", needs: ["top"], rects: [rect((W - lx) / 2, 0, lx, m)] },
    { edge: "South", cursor: "n-resize", needs: ["bottom"], rects: [rect((W - lx) / 2, H - m, lx, m)] },
    { edge: "West", cursor: "e-resize", needs: ["left"], rects: [rect(0, (H - ly) / 2, m, ly)] },
    { edge: "East", cursor: "w-resize", needs: ["right"], rects: [rect(W - m, (H - ly) / 2, m, ly)] },
  ];
  return all.filter((g) => g.needs.every((side) => !tiled[side])).map(({ edge, cursor, rects }) => ({ edge, cursor, rects }));
}

/** Whether (x, y) lies in the rectangle (its right and bottom edges excluded). */
export function inRect(r: GripRect, x: number, y: number): boolean {
  return x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;
}

/** The grip a press at (x, y) would land on, or null when it lands in the dead
 *  zone of the margin or on the mixer. */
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
