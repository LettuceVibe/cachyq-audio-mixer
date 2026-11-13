/** Scale-to-fit for the mixer UI: when the window is smaller than the strips'
 *  natural size, the whole UI is zoomed out just enough that every strip and
 *  bus stays visible — no scrolling at any window size. Never zooms above 1:
 *  extra room is used by stretching strips instead. */

/** Floor against degenerate sizes only: the window minimum (320×240) and any
 *  realistic strip count stay well above it, so everything always fits. */
export const MIN_ZOOM = 0.1;

/** Zoom steps per unit: hundredths in the full mixer; thousandths in Mini, so
 *  the rows' right ends stay on the window's side while it shrinks (a
 *  hundredth is ~5 px on a 500 px row; owner request, 2026-11-12). */
export const ZOOM_STEPS = 100;
export const MINI_ZOOM_STEPS = 1000;

/** Zoom that fits `need` (CSS px at zoom 1) into `have` (window size at zoom 1). */
export function fitZoom(haveW: number, haveH: number, needW: number, needH: number, steps = ZOOM_STEPS): number {
  if (needW <= 0 || needH <= 0 || haveW <= 0 || haveH <= 0) return 1;
  const z = Math.min(1, haveW / needW, haveH / needH);
  // Floored to a step so rounding never leaves a 1px overflow.
  return Math.max(MIN_ZOOM, Math.floor(z * steps) / steps);
}

/** Below this zoom the UI counts as "substantially smaller" and goes compact
 *  (the faders shorten so buttons and text keep their size a while longer). */
export const COMPACT_BELOW = 0.85;

/** Whether to compact: the full layout would need zooming below
 *  COMPACT_BELOW, or the window is too short for it at all and height is the
 *  binding side (compacting is what frees height). */
export function shouldCompact(haveW: number, haveH: number, needW: number, needH: number): boolean {
  if (fitZoom(haveW, haveH, needW, needH) < COMPACT_BELOW) return true;
  return haveH < needH && haveH / needH < haveW / needW;
}

export interface GroupMeasure {
  /** Natural (minimum) width of each strip in the group, CSS px. */
  strips: number[];
  /** Width of the group's label, which sets a floor for an empty group. */
  label: number;
}

/** Natural width of the rack: groups side by side, strips at their minimum. */
export function rackMinWidth(groups: GroupMeasure[], stripGap: number, groupGap: number, padding: number): number {
  const widths = groups.map((g) => {
    const strips = g.strips.reduce((a, b) => a + b, 0) + Math.max(0, g.strips.length - 1) * stripGap;
    return Math.max(g.label, strips);
  });
  return widths.reduce((a, b) => a + b, 0) + Math.max(0, groups.length - 1) * groupGap + 2 * padding;
}
