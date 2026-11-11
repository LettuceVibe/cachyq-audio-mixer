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
