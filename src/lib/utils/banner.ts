/** The top bar's banner (chapter 50 §4.1, the Night skyline look): where the
 *  wordmark goes, and the skyline drawn behind everything. Pure functions, so
 *  they can be tested without a layout engine (chapter 90 P-36). */

export interface BannerWidths {
  /** The left artwork (logo and dials), measured from the banner's left end. */
  left: number;
  /** The same without the dials. */
  leftNoDials: number;
  /** The right cluster (chip, gear, window buttons), to the banner's right end. */
  right: number;
  /** The wordmark. */
  mark: number;
  /** The least distance the wordmark keeps from the artwork and the cluster. */
  gap: number;
}

export interface WordmarkPlace {
  /** The wordmark's left edge from the banner's left end, or null when hidden. */
  x: number | null;
  /** Whether the dial ornaments are shown. */
  dials: boolean;
}

/** Centred on the banner; if that would bring it within `gap` of the left
 *  artwork or the right cluster, centred in the space between them; if it
 *  does not fit there, the dials are hidden and it is placed again; if it
 *  still does not fit, it is hidden (the logo stays). */
export function placeWordmark(width: number, w: BannerWidths): WordmarkPlace {
  const between = (left: number): number | null => {
    const space = width - w.right - left;
    return space >= w.mark + 2 * w.gap ? left + (space - w.mark) / 2 : null;
  };
  const centred = (width - w.mark) / 2;
  if (centred >= w.left + w.gap && centred + w.mark <= width - w.right - w.gap) return { x: centred, dials: true };
  const withDials = between(w.left);
  if (withDials !== null) return { x: withDials, dials: true };
  return { x: between(w.leftNoDials), dials: false };
}

export interface Skyline {
  /** The buildings' silhouette as one SVG path, in a `width` × `height` box. */
  path: string;
  /** The lit windows: 1 px dots with their opacity. */
  windows: Array<{ x: number; y: number; o: number }>;
  width: number;
  height: number;
}

/** A night skyline along the banner: building silhouettes from the bottom
 *  edge up to between a quarter and four fifths of the height, a few lit
 *  windows in each. From a fixed seed, so it is the same on every start and
 *  at every size; drawn wide enough for the widest window and clipped. */
export function skyline(width = 4200, height = 30, seed = 20261111): Skyline {
  let s = seed >>> 0;
  const rnd = () => {
    // A small linear congruential generator: the same numbers everywhere.
    s = (Math.imul(s, 1664525) + 1013904223) >>> 0;
    return s / 4294967296;
  };
  const parts: string[] = [];
  const windows: Skyline["windows"] = [];
  let x = 0;
  while (x < width) {
    const w = 6 + Math.floor(rnd() * 18);
    const h = Math.round(height * (0.25 + rnd() * 0.55));
    const top = height - h;
    parts.push(`M${x} ${height}V${top}H${x + w}V${height}Z`);
    const lit = 2 + Math.floor(rnd() * 4);
    for (let i = 0; i < lit; i++) {
      windows.push({
        x: x + 1 + Math.floor(rnd() * Math.max(1, w - 2)),
        y: top + 1 + Math.floor(rnd() * Math.max(1, h - 2)),
        o: Math.round((0.3 + rnd() * 0.5) * 100) / 100,
      });
    }
    x += w + Math.floor(rnd() * 5);
  }
  return { path: parts.join(""), windows, width, height };
}
