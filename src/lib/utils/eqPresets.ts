/** The EQ preset library: named curves that follow the person from profile to
 *  profile (they live in `ui.toml`, not in a mixer profile).
 *
 *  A preset is the EQ panel's bands only — the fixed LOW / PEAK / PEAK / HIGH
 *  and any extra bells — never the voice-color pad's four, which have their own
 *  control and must survive picking a preset.
 *
 *  Pure list operations: every function returns a new array.
 */
import type { EqBand, EqPreset } from "../types";
import { EQ_FIRST_EXTRA, EQ_MAX_USER_BANDS, EQ_PANEL_DEFAULTS, userBandIndices } from "./eq";

/** Mirrors `EQ_PRESET_NAME_MAX` in cachyq-protocol. */
export const PRESET_NAME_MAX = 48;
/** Mirrors `EQ_PRESET_MAX`. */
export const PRESET_MAX = 100;

/** The bands a preset stores for this strip's EQ: the panel's own. */
export function panelBands(bands: EqBand[]): EqBand[] {
  return userBandIndices(bands).map((i) => ({ ...bands[i]! }));
}

/** `bands` with the panel's bands replaced by a preset's; the voice-color
 *  bands (4..8) are left exactly as they are. */
export function applyPanelBands(bands: EqBand[], preset: EqBand[]): EqBand[] {
  const fixed = [0, 1, 2, 3].map((i) => ({ ...(preset[i] ?? EQ_PANEL_DEFAULTS[i]!) }));
  // An old strip may lack the color bands; keep the slots so extras land at 8.
  const color = bands.slice(4, EQ_FIRST_EXTRA);
  while (color.length < EQ_FIRST_EXTRA - 4) color.push({ kind: "peak", freqHz: 1000, gainDb: 0, q: 1 });
  const extras = preset.slice(4, EQ_MAX_USER_BANDS).map((b) => ({ ...b, kind: "peak" as const }));
  return [...fixed, ...color.map((b) => ({ ...b })), ...extras];
}

/** Two band lists are the same curve (to the precision the panel edits in). */
export function sameBands(a: EqBand[], b: EqBand[]): boolean {
  return (
    a.length === b.length &&
    a.every((x, i) => {
      const y = b[i]!;
      return x.kind === y.kind && Math.abs(x.freqHz - y.freqHz) < 0.5 && Math.abs(x.gainDb - y.gainDb) < 0.05 && Math.abs(x.q - y.q) < 0.02;
    })
  );
}

/** The preset a strip's EQ currently matches, if any. */
export function matchingPreset(presets: EqPreset[], bands: EqBand[]): EqPreset | undefined {
  const mine = panelBands(bands);
  return presets.find((p) => sameBands(p.bands, mine));
}

/** A usable name: no control characters, trimmed, at most PRESET_NAME_MAX. */
export function cleanName(raw: string): string {
  // eslint-disable-next-line no-control-regex
  return [...raw.replace(/[\u0000-\u001f\u007f]/g, "").trim()].slice(0, PRESET_NAME_MAX).join("").trim();
}

const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();

/** The preset called `name` (case does not matter). */
export const findPreset = (presets: EqPreset[], name: string): EqPreset | undefined => presets.find((p) => same(p.name, name));

/** Save `bands` under `name`: a new preset at the end, or — if the name is
 *  taken — an update of that one (keeping its place and spelling). Null for an
 *  unusable name or a full library. */
export function savePreset(presets: EqPreset[], name: string, bands: EqBand[]): EqPreset[] | null {
  const n = cleanName(name);
  if (!n) return null;
  const mine = panelBands(bands);
  if (findPreset(presets, n)) return presets.map((p) => (same(p.name, n) ? { ...p, bands: mine } : p));
  if (presets.length >= PRESET_MAX) return null;
  return [...presets, { name: n, bands: mine }];
}

/** Rename `from` to `to`. Null when `to` is empty or belongs to another preset
 *  (a change of case only, on the same preset, is allowed). */
export function renamePreset(presets: EqPreset[], from: string, to: string): EqPreset[] | null {
  const n = cleanName(to);
  if (!n || !findPreset(presets, from)) return null;
  const clash = findPreset(presets, n);
  if (clash && !same(clash.name, from)) return null;
  return presets.map((p) => (same(p.name, from) ? { ...p, name: n } : p));
}

export const removePreset = (presets: EqPreset[], name: string): EqPreset[] => presets.filter((p) => !same(p.name, name));

/** A name for a new preset: "EQ 1", "EQ 2", … the first not taken. */
export function suggestName(presets: EqPreset[]): string {
  for (let i = 1; ; i++) if (!findPreset(presets, `EQ ${i}`)) return `EQ ${i}`;
}
