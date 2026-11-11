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
import { MAIN_TOKENS, dimFactor, mainColorOf, mainDimOf, mainTokens } from "../utils/mainColor";
import type { Theme } from "../types";
import { ensurePalette, withAlpha } from "../utils/led";
import { LOOK_VARS, lookVars } from "../utils/looks";

/** The stock meter palette (chapter 40 §10.3, owner decision 2026-11-10): an
 *  even blend from #00BA69 (light 0) to #8D00B8 (light 74), per channel,
 *  rounded to nearest with halves up. What a meter shows when neither its
 *  column nor the app-wide colours set a palette, and what anything that is
 *  not 75 valid colours falls back to. The classic pattern (`led.ts`) stays
 *  available as a pattern. */
const STOCK_PALETTE: readonly string[] = Object.freeze([
  "#00BA69", "#02B76A", "#04B56B", "#06B26C", "#08B06D",
  "#0AAD6E", "#0BAB6F", "#0DA870", "#0FA672", "#11A373",
  "#13A174", "#159E75", "#179C76", "#199977", "#1B9778",
  "#1D9479", "#1E927A", "#208F7B", "#228D7C", "#248A7D",
  "#26887E", "#28857F", "#2A8380", "#2C8082", "#2E7E83",
  "#307B84", "#327985", "#337686", "#357487", "#377188",
  "#396F89", "#3B6C8A", "#3D6A8B", "#3F678C", "#41658D",
  "#43628E", "#45608F", "#475D91", "#485A92", "#4A5893",
  "#4C5594", "#4E5395", "#505096", "#524E97", "#544B98",
  "#564999", "#58469A", "#5A449B", "#5B419C", "#5D3F9D",
  "#5F3C9E", "#613A9F", "#6337A1", "#6535A2", "#6732A3",
  "#6930A4", "#6B2DA5", "#6D2BA6", "#6F28A7", "#7026A8",
  "#7223A9", "#7421AA", "#761EAB", "#781CAC", "#7A19AD",
  "#7C17AE", "#7E14AF", "#8012B1", "#820FB2", "#830DB3",
  "#850AB4", "#8708B5", "#8905B6", "#8B03B7", "#8D00B8"
]);
export const stockPalette = (): string[] => [...STOCK_PALETTE];

/** How bright an unlit light is next to a lit one. */
export const UNLIT_ALPHA = 0.16;

interface Palette {
  lit: readonly string[];
  dim: readonly string[];
}
const paletteOf = (colors: readonly string[] | null | undefined): Palette => {
  const lit = ensurePalette(colors, stockPalette());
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

/** Show `colors` on the meters (or the stock palette when they are not a full valid palette). */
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
    // Unset leaves the stylesheet's `var(--knob-color, var(--look-lit))` fallback in charge.
    for (const name of LOOK_VARS) {
      if (vars[name]) style.setProperty(name, vars[name]);
      else style.removeProperty(name);
    }
    // The MAIN APP colour: every token it gives goes on the root; with
    // neither the colour nor the dim set they come off and the stylesheet's
    // stock values apply, which are the stock colour at the stock dim
    // (chapter 50 §1.9). The DIM control: one factor for every piece with a
    // colour of its own; unset, the stylesheet's stock factor applies, and a
    // dim set to 0 puts 1 on the root over it.
    const dimSet = theme.mainDim != null;
    if (dimSet) style.setProperty("--dim-factor", String(Math.round(dimFactor(theme.mainDim) * 1000) / 1000));
    else style.removeProperty("--dim-factor");
    const main = theme.mainColor || dimSet ? mainTokens(mainColorOf(theme), mainDimOf(theme)) : null;
    for (const name of Object.keys(MAIN_TOKENS)) {
      if (main) style.setProperty(name, main[name]!);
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
