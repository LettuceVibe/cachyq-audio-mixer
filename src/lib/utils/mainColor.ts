/** The MAIN APP colour (chapter 50 §1.9, §4.1; chapter 60 §7.10): one colour
 *  from which every colour of the app's own look that has no control of its
 *  own is worked out. Each token keeps its own lightness, its share of the
 *  stock colour's saturation and its few degrees of hue offset; the hue and
 *  the saturation come from the chosen colour. With the stock colour every
 *  token is the owner's design exactly. Pure functions. */

/** The design's neon: the colour the rule is measured from. With it and no
 *  dim every token is the owner's design exactly (`MAIN_TOKENS`). */
export const MAIN_STOCK = "#8EE1BD";

/** What an unset MAIN APP colour and an unset dim show (owner decision,
 *  2026-11-11: "make the current colors the default"). The stylesheet's
 *  token values and its `--dim-factor` are `mainTokens(MAIN_DEFAULT,
 *  DIM_DEFAULT)` and `dimFactor(DIM_DEFAULT)`, so the stock look is drawn
 *  before any script runs. */
export const MAIN_DEFAULT = "#3B3D3C";
export const DIM_DEFAULT = 0.07;

/** The MAIN APP colour in force: the one set, else the stock one. */
export const mainColorOf = (t: { mainColor?: string | null }): string => t.mainColor ?? MAIN_DEFAULT;
/** The dim in force: the one set (0 included), else the stock one. */
export const mainDimOf = (t: { mainDim?: number | null }): number => t.mainDim ?? DIM_DEFAULT;

/** Every token that follows the MAIN APP colour, with its stock value. */
export const MAIN_TOKENS: Readonly<Record<string, string>> = Object.freeze({
  "--bg-0": "#020504",
  "--bg-1": "#020604",
  "--bg-2": "#040A08",
  "--bg-3": "#020604",
  "--bg-4": "#0A1F17",
  "--border-0": "#123F2E",
  "--border-1": "#1C7F5B",
  "--sep": "#0F3A2A",
  "--text-2": "#B7D6C9",
  "--text-3": "#6A9382",
  "--icon-dim": "#7CA593",
  "--accent": "#8EE1BD",
  "--accent-hot": "#B9EED6",
  "--neon-glow": "#03B868",
  "--panel-glow": "#0A9C5E",
  "--haze": "#04462A",
  "--chip-edge": "#2FA57A",
  "--tick": "#2B6E55",
  "--meter-off": "#0E2A1F",
  "--track-fill": "#010302",
  "--track-edge": "#0F3526",
  "--knob-track": "#12382A",
  "--knob-cap": "#06120E",
  "--knob-cap-edge": "#11402F",
  "--handle-fill": "#07130E",
  "--chip-fill": "#020806",
});

export type Hsl = [h: number, s: number, l: number];

/** `#RRGGBB` (either case) to its three channels, or null. */
export function parseHex(hex: string): [number, number, number] | null {
  const m = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(hex.trim());
  return m ? [parseInt(m[1]!, 16), parseInt(m[2]!, 16), parseInt(m[3]!, 16)] : null;
}

/** Channels 0 to 255 to hue in degrees, saturation and lightness 0 to 1, as CSS defines them. */
export function rgbToHsl(r: number, g: number, b: number): Hsl {
  const [R, G, B] = [r / 255, g / 255, b / 255];
  const max = Math.max(R, G, B);
  const min = Math.min(R, G, B);
  const l = (max + min) / 2;
  const d = max - min;
  if (d === 0) return [0, 0, l];
  const s = d / (1 - Math.abs(2 * l - 1));
  let h = max === R ? ((G - B) / d) % 6 : max === G ? (B - R) / d + 2 : (R - G) / d + 4;
  h *= 60;
  return [h < 0 ? h + 360 : h, s, l];
}

/** The reverse, each channel rounded half up (the small term keeps a channel
 *  that is exactly a half from falling to floating-point error). */
export function hslToRgb(h: number, s: number, l: number): [number, number, number] {
  const hue = ((h % 360) + 360) % 360;
  const c = (1 - Math.abs(2 * l - 1)) * s;
  const x = c * (1 - Math.abs(((hue / 60) % 2) - 1));
  const m = l - c / 2;
  const [r, g, b] = hue < 60 ? [c, x, 0] : hue < 120 ? [x, c, 0] : hue < 180 ? [0, c, x] : hue < 240 ? [0, x, c] : hue < 300 ? [x, 0, c] : [c, 0, x];
  const ch = (v: number) => Math.min(255, Math.max(0, Math.floor((v + m) * 255 + 0.5 + 1e-9)));
  return [ch(r), ch(g), ch(b)];
}

const toHex = (rgb: readonly number[]): string => "#" + rgb.map((v) => v.toString(16).padStart(2, "0")).join("").toUpperCase();

const STOCK_HSL = rgbToHsl(...parseHex(MAIN_STOCK)!);

/** Each token's constants, from its stock value in full precision: its hue
 *  offset from the stock colour, its share of the stock saturation, and its
 *  own lightness. */
const CONSTANTS: Array<{ token: string; dh: number; k: number; l: number }> = Object.entries(MAIN_TOKENS).map(([token, hex]) => {
  const [h, s, l] = rgbToHsl(...parseHex(hex)!);
  return { token, dh: h - STOCK_HSL[0], k: s / STOCK_HSL[1], l };
});

/** How much of its lightness a token keeps at full dim. */
export const DIM_FLOOR = 0.25;

/** The share of lightness left at a dim of 0 (none) to 1 (full). */
export function dimFactor(dim: number | null | undefined): number {
  const d = Number.isFinite(dim) ? Math.min(1, Math.max(0, dim as number)) : 0;
  return 1 - (1 - DIM_FLOOR) * d;
}

/** The token values a MAIN APP colour gives, dimmed by `dim` (0 to 1): every
 *  token keeps its hue and saturation and loses the same share of its
 *  lightness. With the stock colour (or one that is not `#RRGGBB`) and no
 *  dim, the stock values themselves. */
export function mainTokens(color: string | null | undefined, dim: number | null = 0): Record<string, string> {
  const rgb = parseHex(color ?? MAIN_STOCK) ?? parseHex(MAIN_STOCK)!;
  const f = dimFactor(dim);
  if (toHex(rgb) === MAIN_STOCK && f === 1) return { ...MAIN_TOKENS };
  const [hm, sm] = rgbToHsl(...rgb);
  const out: Record<string, string> = {};
  for (const { token, dh, k, l } of CONSTANTS) out[token] = toHex(hslToRgb(hm + dh, Math.min(1, k * sm), l * f));
  return out;
}

/** Recolours the banner picture's pixels in place by the same rule (chapter
 *  50 §4.1): a pixel keeps its lightness and alpha, its hue turns with the
 *  colour's and its saturation is scaled by the colour's share of the stock
 *  saturation. `data` is RGBA, four bytes a pixel. */
export function recolourPixels(data: Uint8ClampedArray | number[], color: string | null | undefined, dim: number | null = 0): void {
  const rgb = parseHex(color ?? MAIN_STOCK) ?? parseHex(MAIN_STOCK)!;
  const f = dimFactor(dim);
  if (toHex(rgb) === MAIN_STOCK && f === 1) return;
  const [hm, sm] = rgbToHsl(...rgb);
  const turn = hm - STOCK_HSL[0];
  const share = sm / STOCK_HSL[1];
  for (let i = 0; i + 3 < data.length; i += 4) {
    const [h, s, l0] = rgbToHsl(data[i]!, data[i + 1]!, data[i + 2]!);
    // The dim takes hold with a pixel's saturation, so the near-white
    // lettering keeps its brightness.
    const l = l0 * (1 - (1 - f) * Math.min(1, s / 0.25));
    const [r, g, b] = hslToRgb(h + turn, Math.min(1, s * share), l);
    data[i] = r;
    data[i + 1] = g;
    data[i + 2] = b;
  }
}
