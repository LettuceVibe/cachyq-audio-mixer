/** The EQ panel's editing rules (chapter 40 §3.2, §11.3; chapter 10 rules
 *  tested as group P). Pure: every function returns new values. */
import type { EqBand, EqParams, EqPreset } from "../types";
import {
  EQ_COLOR_DEFAULTS,
  EQ_FIRST_EXTRA,
  EQ_MAX_HZ,
  EQ_MAX_USER_BANDS,
  EQ_MIN_HZ,
  EQ_PANEL_DEFAULTS,
  addPanelBand,
  removePanelBand,
  userBandIndices,
} from "./eq";
import { EQ_GRAPH_DB } from "./eqCurve";
import { cleanName, findPreset } from "./eqPresets";
import { clamp, roundTo } from "./round";

/** Neighbours of a fixed band keep this factor of distance in frequency. */
const FIXED_MARGIN = 1.1;
const Q_FACTOR = 1.15;

/** Q after one wheel notch over a handle. */
export function wheelQ(q: number, up: boolean): number {
  return roundTo(clamp(up ? q * Q_FACTOR : q / Q_FACTOR, 0.1, 10), 0.01);
}

/** A frequency as the panel prints it: `400`, `2.5k`, `10k`. */
export function freqText(f: number): string {
  if (f < 1000) return String(Math.round(f));
  if (f < 10000) return `${(f / 1000).toFixed(1)}k`;
  return `${Math.round(f / 1000)}k`;
}

const KIND_TEXT: Record<EqBand["kind"], string> = { low_shelf: "LOW", peak: "PEAK", high_shelf: "HIGH" };

export function kindText(band: EqBand): string {
  return KIND_TEXT[band.kind];
}

/** A signed gain with one decimal: `+3.0`, `0.0`, `-2.3`. */
export function signedDb(v: number): string {
  return (v > 0 ? "+" : "") + v.toFixed(1);
}

/** The two lines of a band chip. */
export function bandChip(band: EqBand): { kind: string; detail: string } {
  return {
    kind: kindText(band),
    detail: `${freqText(band.freqHz)}Hz ${signedDb(band.gainDb)}dB Q${band.q.toFixed(1)}`,
  };
}

/** Where a fixed band (slot 0–3) may be dragged: [low, high] in Hz. */
export function fixedBandRange(bands: EqBand[], slot: number): [number, number] {
  const below = slot > 0 ? bands[slot - 1] : undefined;
  const above = slot < 3 ? bands[slot + 1] : undefined;
  const lo = below ? below.freqHz * FIXED_MARGIN : EQ_MIN_HZ;
  const hi = above ? above.freqHz / FIXED_MARGIN : EQ_MAX_HZ;
  return [lo, Math.max(lo, hi)];
}

/** The stored frequency for a drag of a band to `f` Hz. */
export function dragFrequency(bands: EqBand[], slot: number, f: number): number {
  const [lo, hi] = slot < 4 ? fixedBandRange(bands, slot) : [EQ_MIN_HZ, EQ_MAX_HZ];
  return Math.round(clamp(f, lo, hi));
}

/** Opening the panel: fixed bands re-sorted by frequency when out of order. */
export function sortFixedBands(bands: EqBand[]): EqBand[] {
  const n = Math.min(4, bands.length);
  const freqs = bands.slice(0, n).map((b) => b.freqHz);
  if (freqs.every((f, i) => i === 0 || freqs[i - 1]! <= f)) return bands;
  const sorted = [...freqs].sort((a, b) => a - b);
  return bands.map((b, i) => (i < n ? { ...b, freqHz: sorted[i]! } : b));
}

/** Whether the fixed bands are out of order (opening the panel fixes it). */
export function fixedBandsUnsorted(bands: EqBand[]): boolean {
  return sortFixedBands(bands) !== bands;
}

function editBand(eq: EqParams, slot: number, patch: (b: EqBand) => EqBand): EqParams {
  const old = eq.bands[slot];
  if (!old) return eq;
  return { enabled: true, bands: eq.bands.map((b, i) => (i === slot ? patch(b) : b)) };
}

/** Clamps and rounds a dragged gain. */
export function dragGain(g: number): number {
  return roundTo(clamp(g, -EQ_GRAPH_DB, EQ_GRAPH_DB), 0.1);
}

/** A handle dragged to (f, gain). Switches the EQ on. */
export function dragBand(eq: EqParams, slot: number, f: number, gainDb: number): EqParams {
  return editBand(eq, slot, (b) => ({ ...b, freqHz: dragFrequency(eq.bands, slot, f), gainDb: dragGain(gainDb) }));
}

/** One wheel notch over a handle. Switches the EQ on. */
export function wheelBand(eq: EqParams, slot: number, up: boolean): EqParams {
  return editBand(eq, slot, (b) => ({ ...b, q: wheelQ(b.q, up) }));
}

/** Double-click on a handle: gain 0 dB. Switches the EQ on. */
export function zeroBandGain(eq: EqParams, slot: number): EqParams {
  return editBand(eq, slot, (b) => ({ ...b, gainDb: 0 }));
}

/** The factory Q of a slot: 0.7 for shelves, 1.0 for bells and extras. */
export function defaultQ(eq: EqParams, slot: number): number {
  if (slot < 4) return EQ_PANEL_DEFAULTS[slot]!.q;
  return eq.bands[slot]?.kind === "peak" || slot >= EQ_FIRST_EXTRA ? 1 : 0.7;
}

/** Right-click "Reset frequency": the factory frequency, held between the
 *  neighbours as a drag is. Fixed bands only. Switches the EQ on. */
export function resetBandFreq(eq: EqParams, slot: number): EqParams {
  if (slot >= 4) return eq;
  return editBand(eq, slot, (b) => ({ ...b, freqHz: dragFrequency(eq.bands, slot, EQ_PANEL_DEFAULTS[slot]!.freqHz) }));
}

export function resetBandQ(eq: EqParams, slot: number): EqParams {
  return editBand(eq, slot, (b) => ({ ...b, q: defaultQ(eq, slot) }));
}

/** Right-click "Reset band": gain 0, factory Q and (fixed bands) frequency. */
export function resetBand(eq: EqParams, slot: number): EqParams {
  return resetBandQ(resetBandFreq(zeroBandGain(eq, slot), slot), slot);
}

/** + BAND. Leaves the on/off state as it is; null when the panel is full. */
export function addBand(eq: EqParams): EqParams | null {
  const bands = addPanelBand(eq.bands);
  return bands ? { ...eq, bands } : null;
}

/** Removes an extra band. Leaves the on/off state as it is. */
export function removeBand(eq: EqParams, slot: number): EqParams {
  const bands = removePanelBand(eq.bands, slot);
  return bands === eq.bands ? eq : { ...eq, bands };
}

/** RESET: fixed bands to their defaults, extras removed, slots 4–7 and the
 *  on/off state kept. */
export function resetAllBands(eq: EqParams): EqParams {
  const colour = eq.bands.slice(4, EQ_FIRST_EXTRA).map((b) => ({ ...b }));
  for (let i = colour.length; i < 4; i++) colour.push({ ...EQ_COLOR_DEFAULTS[i]! });
  return { ...eq, bands: [...EQ_PANEL_DEFAULTS.map((b) => ({ ...b })), ...colour] };
}

/** The panel band shown before `slot` (for moving the selection). */
export function bandBefore(bands: EqBand[], slot: number): number | null {
  const panel = userBandIndices(bands);
  const i = panel.indexOf(slot);
  return i > 0 ? panel[i - 1]! : null;
}

/** The Delete key: removes the selected extra band and selects the one
 *  before it; does nothing while a text field has focus or for a fixed band. */
export function deleteSelected(
  eq: EqParams,
  selected: number | null,
  typing: boolean,
): { eq: EqParams; selected: number | null } {
  if (typing || selected === null || selected < EQ_FIRST_EXTRA || selected >= eq.bands.length) return { eq, selected };
  return { eq: removeBand(eq, selected), selected: bandBefore(eq.bands, selected) };
}

/** Whether + BAND is offered. */
export function canAddBand(bands: EqBand[]): boolean {
  return bands.length >= EQ_FIRST_EXTRA && userBandIndices(bands).length < EQ_MAX_USER_BANDS;
}

/** The preset save button's caption for the typed name. */
export function presetSaveLabel(name: string, presets: EqPreset[]): "SAVE" | "REPLACE" {
  const n = cleanName(name);
  return n && findPreset(presets, n) ? "REPLACE" : "SAVE";
}
