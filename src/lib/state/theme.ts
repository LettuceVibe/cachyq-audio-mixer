/** The live look: knob and button colours as CSS variables, and the meters'
 *  75 lights as plain arrays the canvas renderers read on every draw.
 *
 *  Like the meter data itself, none of this is reactive state: a palette change
 *  is rare, and the meters repaint through `onPaletteChange` + `markDirty`
 *  rather than through the component tree.
 *
 *  A column may have colours of its own (utils/looks.ts). Its knobs and
 *  buttons pick them up as CSS variables on the column's element; its meters
 *  ask for `ledColors(meterKey)`, which finds the column through
 *  `setMeterColumns` (meter keys carry ids, column colours are keyed by name).
 */
import type { Theme } from "../types";
import { classicPalette, ensurePalette, withAlpha } from "../utils/led";
import { LOOK_VARS, lookVars } from "../utils/looks";

/** How bright an unlit light is next to a lit one. */
export const UNLIT_ALPHA = 0.16;

interface Palette {
  lit: readonly string[];
  dim: readonly string[];
}
const paletteOf = (colors: readonly string[] | null | undefined): Palette => {
  const lit = ensurePalette(colors, classicPalette());
  return { lit, dim: lit.map((c) => withAlpha(c, UNLIT_ALPHA)) };
};

let base: Palette = paletteOf(null);
/** Column key → its own palette (only columns that have one). */
let own = new Map<string, Palette>();
/** Meter id (`s:3`, `b:A1`) → column key. */
let meterColumns = new Map<string, string>();
const listeners = new Set<() => void>();

/** `s:3` and `a:3:firefox` are both strip 3's column. */
const meterId = (key: string): string => (key.startsWith("a:") ? `s:${key.split(":")[1]}` : key);

function paletteFor(key: string | undefined): Palette {
  if (key === undefined) return base;
  const column = meterColumns.get(meterId(key));
  return (column !== undefined && own.get(column)) || base;
}

/** The 75 lit colours, quiet to loud, for meter `key` (app-wide without one). */
export const ledColors = (key?: string): readonly string[] => paletteFor(key).lit;
/** The same lights switched off. */
export const ledDimColors = (key?: string): readonly string[] => paletteFor(key).dim;

/** Called whenever any palette changes; returns unsubscribe. */
export function onPaletteChange(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}
const changed = () => {
  for (const cb of listeners) cb();
};

/** Show `colors` on the meters (or classic when they are not a full valid palette). */
export function setLedPalette(colors: readonly string[] | null | undefined): void {
  base = paletteOf(colors);
  changed();
}

/** Which column each meter belongs to: meter id (`s:<id>` / `b:<bus>`) → column key. */
export function setMeterColumns(map: ReadonlyMap<string, string>): void {
  const same = map.size === meterColumns.size && [...map].every(([k, v]) => meterColumns.get(k) === v);
  if (same) return;
  meterColumns = new Map(map);
  changed();
}

/** Apply a saved theme to the whole UI. */
export function applyTheme(theme: Theme): void {
  if (typeof document !== "undefined") {
    const style = document.documentElement.style;
    const vars = lookVars(theme);
    // Unset leaves the stylesheet's `var(--knob-color, var(--accent))` fallback in charge.
    for (const name of LOOK_VARS) {
      if (vars[name]) style.setProperty(name, vars[name]);
      else style.removeProperty(name);
    }
  }
  base = paletteOf(theme.ledColors);
  own = new Map();
  for (const [key, look] of Object.entries(theme.columns ?? {})) {
    if (look.ledColors.length > 0) own.set(key, paletteOf(look.ledColors));
  }
  changed();
}
