/** Colours per column: the app-wide look, overridden field by field by a
 *  column's own (`Theme.columns`). Pure — the Colors panel edits through these,
 *  strips turn the result into CSS variables, meters into palettes.
 *
 *  Columns are keyed by name (`in:<label>` / `bus:<label>`), not by id: the
 *  colours live in `ui.toml`, which every profile shares, and a name is what a
 *  column is recognised by across profiles. Renaming a column moves its
 *  colours (`renameColumnLook`).
 */
import type { Look, StripState, Theme } from "../types";
import { normalizeHex } from "./led";

/** The single-colour fields of a look (the palette is `ledColors`). */
export type ColorField =
  | "knobColor"
  | "knobPointer"
  | "buttonA"
  | "buttonB"
  | "buttonMute"
  | "buttonSolo"
  | "buttonDyn"
  | "buttonEq"
  | "buttonColor";
export const COLOR_FIELDS: readonly ColorField[] = [
  "knobColor",
  "knobPointer",
  "buttonA",
  "buttonB",
  "buttonMute",
  "buttonSolo",
  "buttonDyn",
  "buttonEq",
  "buttonColor",
];

/** Which fields each tab of the Colors panel owns (what its RESET clears). */
export const KNOB_FIELDS: readonly ColorField[] = ["knobColor", "knobPointer"];
export const BUTTON_FIELDS: readonly ColorField[] = ["buttonA", "buttonB", "buttonMute", "buttonSolo", "buttonDyn", "buttonEq", "buttonColor"];

export const emptyLook = (): Look => ({
  knobColor: null,
  knobPointer: null,
  ledColors: [],
  buttonA: null,
  buttonB: null,
  buttonMute: null,
  buttonSolo: null,
  buttonDyn: null,
  buttonEq: null,
  buttonColor: null,
});

export const stockTheme = (): Theme => ({ ...emptyLook(), meterBottom: null, meterTop: null, columns: {} });

/** Whatever a file or an older shell sent, with every field present. */
export function normalizeTheme(t: Partial<Theme> | null | undefined): Theme {
  const columns: Record<string, Look> = {};
  for (const [k, v] of Object.entries(t?.columns ?? {})) columns[k] = { ...emptyLook(), ...v, ledColors: [...(v?.ledColors ?? [])] };
  return { ...stockTheme(), ...t, ledColors: [...(t?.ledColors ?? [])], columns };
}

export function columnKey(kind: "strip" | "bus", label: string): string {
  return `${kind === "strip" ? "in" : "bus"}:${label}`;
}

// A field a kept literal or an older record leaves out (`undefined`) is unset, like `null`.
const isEmpty = (l: Look) => COLOR_FIELDS.every((f) => l[f] == null) && l.ledColors.length === 0;

/** The colours set for `key` (null = app-wide), each field falling back to
 *  the app-wide one. Still null / empty where nothing is set at all. */
export function lookOf(theme: Theme, key: string | null): Look {
  const own = key === null ? undefined : theme.columns[key];
  const out = emptyLook();
  for (const f of COLOR_FIELDS) out[f] = own?.[f] ?? theme[f] ?? null;
  out.ledColors = own && own.ledColors.length > 0 ? own.ledColors : theme.ledColors;
  return out;
}

/** Whether `key` sets `field` itself (rather than following the app-wide colour). */
export function hasOwn(theme: Theme, key: string, field: ColorField | "ledColors"): boolean {
  const own = theme.columns[key];
  if (!own) return false;
  return field === "ledColors" ? own.ledColors.length > 0 : own[field] != null;
}

/** Whether column `key` has any colour of its own. */
export const hasLook = (theme: Theme, key: string): boolean => !!theme.columns[key] && !isEmpty(theme.columns[key]!);

/** `theme` with `field` of `key` (null = app-wide) set to `value` (null =
 *  unset). An invalid colour changes nothing. Never mutates `theme`. */
export function withColor(theme: Theme, key: string | null, field: ColorField, value: string | null): Theme {
  const hex = value === null ? null : normalizeHex(value);
  if (value !== null && hex === null) return theme;
  if (key === null) return { ...theme, [field]: hex };
  return withColumn(theme, key, { ...(theme.columns[key] ?? emptyLook()), [field]: hex });
}

/** `theme` with the meter palette of `key` (null = app-wide) set; empty = unset. */
export function withPalette(theme: Theme, key: string | null, colors: readonly string[]): Theme {
  if (key === null) return { ...theme, ledColors: [...colors] };
  return withColumn(theme, key, { ...(theme.columns[key] ?? emptyLook()), ledColors: [...colors] });
}

/** `theme` with `fields` (and the palette when `palette`) of `key` unset. */
export function cleared(theme: Theme, key: string | null, fields: readonly ColorField[], palette = false): Theme {
  let next = theme;
  for (const f of fields) next = withColor(next, key, f, null);
  return palette ? withPalette(next, key, []) : next;
}

function withColumn(theme: Theme, key: string, look: Look): Theme {
  const columns = { ...theme.columns };
  if (isEmpty(look)) delete columns[key];
  else columns[key] = look;
  return { ...theme, columns };
}

/** A column was renamed: its colours go with it (replacing any the new name
 *  had). With `keep` — another column still has the old name — they are
 *  copied instead, so that one keeps its colours too. */
export function renameColumnLook(theme: Theme, from: string, to: string, keep = false): Theme {
  const look = theme.columns[from];
  if (!look || from === to) return theme;
  const columns = { ...theme.columns };
  if (!keep) delete columns[from];
  columns[to] = look;
  return { ...theme, columns };
}

/** Dark or light text, whichever reads better on `hex`. */
export function inkFor(hex: string): string {
  const h = normalizeHex(hex) ?? "#000000";
  const ch = (i: number) => {
    const c = parseInt(h.slice(i, i + 2), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  };
  const lum = 0.2126 * ch(1) + 0.7152 * ch(3) + 0.0722 * ch(5);
  // Contrast against near-black (#141414, lum ≈ 0.007) vs white.
  return (lum + 0.05) / 0.057 >= 1.05 / (lum + 0.05) ? "#141414" : "#FFFFFF";
}

/** CSS variables for the colours of `look` that are set: on `:root` for the
 *  app-wide look, on a column's element for its own. Unset ones are absent,
 *  so the stylesheet's fallbacks (the stock `--look-lit` and `--look-pointer`) apply. */
export function lookVars(look: Look): Record<string, string> {
  const vars: Record<string, string> = {};
  const put = (name: string, hex: string | null | undefined, ink?: string) => {
    if (hex == null) return;
    vars[name] = hex;
    if (ink) vars[ink] = inkFor(hex);
  };
  put("--knob-color", look.knobColor);
  put("--knob-pointer", look.knobPointer);
  put("--btn-a", look.buttonA);
  put("--btn-b", look.buttonB);
  put("--btn-mute", look.buttonMute, "--btn-mute-ink");
  put("--btn-solo", look.buttonSolo, "--btn-solo-ink");
  // DYN, EQ and COLOR use the lit-routing recipe, whose text is the lit colour: no ink.
  put("--btn-dyn", look.buttonDyn);
  put("--btn-eq", look.buttonEq);
  put("--btn-color", look.buttonColor);
  return vars;
}

/** Every variable `lookVars` may set (to clear the ones a look no longer sets). */
export const LOOK_VARS = [
  "--knob-color",
  "--knob-pointer",
  "--btn-a",
  "--btn-b",
  "--btn-mute",
  "--btn-mute-ink",
  "--btn-solo",
  "--btn-solo-ink",
  "--btn-dyn",
  "--btn-eq",
  "--btn-color",
] as const;

/** `lookVars` for a column: only what it sets itself, so it inherits the
 *  app-wide variables from `:root` for the rest. */
export function columnVars(theme: Theme, key: string): Record<string, string> {
  const own = theme.columns[key];
  return own ? lookVars(own) : {};
}

/** Whether a strip is drawn dimmed (chapter 10 §5.10): only when its chosen
 *  device is missing. A strip with no device chosen looks like the others
 *  (owner request, 2026-12-25). */
export function stripDimmed(s: Pick<StripState, "online" | "kind" | "hwKey">): boolean {
  return !s.online && !(s.kind === "hardware" && s.hwKey === null);
}
