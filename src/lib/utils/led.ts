/** The meters' lights: 75 programmable lines from -60 dBFS (first) to 0 dBFS
 *  (last), plus the colour maths and ready-made patterns behind the editor.
 *
 *  Pure functions only — the meters, the editor and the tests share them.
 */

export const LED_COUNT = 75;
/** Level at the bottom of the first light. */
export const LED_FLOOR_DB = -60;
/** Each light is 0.8 dB tall. */
export const LED_STEP_DB = 60 / LED_COUNT;

/** How many lights, counted from the quiet end, a level lights. */
export function litLeds(db: number): number {
  if (!(db > LED_FLOOR_DB)) return 0; // also catches NaN and -Infinity
  // The epsilon keeps a level sitting exactly on a light's edge from losing
  // that light to floating-point error.
  return Math.min(LED_COUNT, Math.floor((db - LED_FLOOR_DB) / LED_STEP_DB + 1e-9));
}

/** Level at the bottom edge of light `i`. */
export const ledBottomDb = (i: number): number => LED_FLOOR_DB + i * LED_STEP_DB;

// ---- colours --------------------------------------------------------------

export type Rgb = [number, number, number];

/** `#abc` / `#AABBCC` as `#AABBCC`; anything else is null.
 *  Mirrors `cachyq_protocol::normalize_hex`. */
export function normalizeHex(s: string): string | null {
  const m = /^#([0-9a-f]{6}|[0-9a-f]{3})$/i.exec(s.trim());
  if (!m) return null;
  const h = m[1]!.toUpperCase();
  return h.length === 3 ? `#${[...h].map((c) => c + c).join("")}` : `#${h}`;
}

export function hexToRgb(hex: string): Rgb {
  const h = normalizeHex(hex) ?? "#000000";
  return [parseInt(h.slice(1, 3), 16), parseInt(h.slice(3, 5), 16), parseInt(h.slice(5, 7), 16)];
}

export function rgbToHex([r, g, b]: Rgb): string {
  const c = (v: number) => Math.max(0, Math.min(255, Math.round(v))).toString(16).padStart(2, "0");
  return `#${c(r)}${c(g)}${c(b)}`.toUpperCase();
}

/** Straight blend of two colours; `t` 0 is `a`, 1 is `b`. */
export function mix(a: string, b: string, t: number): string {
  const [ra, rb] = [hexToRgb(a), hexToRgb(b)];
  return rgbToHex([0, 1, 2].map((i) => ra[i]! + (rb[i]! - ra[i]!) * t) as Rgb);
}

/** `h` in degrees (any value wraps), `s` and `v` in 0..1. */
export function hsvToRgb(h: number, s: number, v: number): Rgb {
  const hue = ((h % 360) + 360) % 360;
  const f = (n: number) => {
    const k = (n + hue / 60) % 6;
    return v - v * s * Math.max(0, Math.min(k, 4 - k, 1));
  };
  return [f(5) * 255, f(3) * 255, f(1) * 255];
}

/** Hue in degrees (0..360), saturation and value in 0..1. */
export function rgbToHsv([r, g, b]: Rgb): [number, number, number] {
  const [rn, gn, bn] = [r / 255, g / 255, b / 255];
  const max = Math.max(rn, gn, bn);
  const d = max - Math.min(rn, gn, bn);
  let h = 0;
  if (d > 0) {
    if (max === rn) h = ((gn - bn) / d) % 6;
    else if (max === gn) h = (bn - rn) / d + 2;
    else h = (rn - gn) / d + 4;
    h *= 60;
    if (h < 0) h += 360;
  }
  return [h, max === 0 ? 0 : d / max, max];
}

export const hsvToHex = (h: number, s: number, v: number): string => rgbToHex(hsvToRgb(h, s, v));
export const hexToHsv = (hex: string): [number, number, number] => rgbToHsv(hexToRgb(hex));

/** `#RRGGBB` as a CSS colour at the given opacity (the dim, unlit look). */
export function withAlpha(hex: string, alpha: number): string {
  const [r, g, b] = hexToRgb(hex);
  return `rgba(${r},${g},${b},${alpha})`;
}

// ---- palettes -------------------------------------------------------------

/** The stock meter colours; `tokens.css` carries the same three. */
export interface ClassicColors {
  green: string;
  amber: string;
  red: string;
}
export const CLASSIC: ClassicColors = { green: "#2BD96A", amber: "#F5B800", red: "#FF453A" };

/** Green up to -18 dB, amber up to -6 dB, red above — where the bars have
 *  always changed colour. Counted in lights so no float edge decides it:
 *  -18 dB is 52.5 lights above the floor, -6 dB is 67.5. */
export function classicPalette(c: ClassicColors = CLASSIC): string[] {
  return Array.from({ length: LED_COUNT }, (_, i) => (i < 52 ? c.green : i < 67 ? c.amber : c.red));
}

export const solidPalette = (color: string): string[] => Array<string>(LED_COUNT).fill(normalizeHex(color) ?? "#000000");

/** Colour stops (position 0..1 along the meter) blended into 75 lights. */
export function multiStop(stops: ReadonlyArray<readonly [number, string]>): string[] {
  return Array.from({ length: LED_COUNT }, (_, i) => {
    const t = i / (LED_COUNT - 1);
    let k = 0;
    while (k < stops.length - 2 && t > stops[k + 1]![0]) k++;
    const [t0, c0] = stops[k]!;
    const [t1, c1] = stops[k + 1]!;
    return mix(c0, c1, t1 === t0 ? 0 : Math.max(0, Math.min(1, (t - t0) / (t1 - t0))));
  });
}

/** `from` at the quiet end, blending to `to` at the loud end. */
export const gradientPalette = (from: string, to: string): string[] =>
  multiStop([
    [0, from],
    [1, to],
  ]);

/** Cool to hot: blue, cyan, green, yellow, red. */
export function rainbowPalette(): string[] {
  return Array.from({ length: LED_COUNT }, (_, i) => hsvToHex(240 - (240 * i) / (LED_COUNT - 1), 1, 1));
}

/** Blocks of `width` lights alternating between two colours, starting with `a`. */
export function stripesPalette(a: string, b: string, width = 5): string[] {
  return Array.from({ length: LED_COUNT }, (_, i) => (Math.floor(i / width) % 2 === 0 ? a : b));
}

export const firePalette = (): string[] =>
  multiStop([
    [0, "#4A0A00"],
    [0.35, "#D42A00"],
    [0.65, "#FF8A00"],
    [0.9, "#FFD84A"],
    [1, "#FFFFFF"],
  ]);

export const icePalette = (): string[] =>
  multiStop([
    [0, "#0A2A66"],
    [0.5, "#1FA3FF"],
    [0.85, "#7FF0FF"],
    [1, "#FFFFFF"],
  ]);

/** Same lights in the same colours (case does not matter). */
export function samePalette(a: readonly string[], b: readonly string[]): boolean {
  return a.length === b.length && a.every((c, i) => c.toUpperCase() === b[i]!.toUpperCase());
}

/** A usable palette: exactly 75 valid colours, else `fallback`. */
export function ensurePalette(colors: readonly string[] | null | undefined, fallback: string[]): string[] {
  if (!colors || colors.length !== LED_COUNT) return fallback;
  const out = colors.map(normalizeHex);
  return out.every((c): c is string => c !== null) ? out : fallback;
}
