/** App-wide preferences: knob / meter colours and the EQ preset library.
 *
 *  They belong to the person, not to a mixer profile, so they live in `ui.toml`
 *  and are untouched by switching profiles. The frontend is their only writer:
 *  they are read once at startup and every change is sent as the whole set, so
 *  a late snapshot from the engine can never undo an edit.
 */
import type { EasyRoute, EqBand, EqPreset, StripKeys, Theme, UiPrefs } from "../types";
import { patchKeys } from "../utils/easyRoute";
import { ipc } from "../ipc";
import { ensurePalette, normalizeHex, samePalette } from "../utils/led";
import { removePreset, renamePreset, savePreset } from "../utils/eqPresets";
import { applyTheme, stockPalette } from "./theme";
import {
  COLOR_FIELDS,
  cleared,
  lookOf,
  normalizeTheme,
  renameColumnLook,
  stockTheme,
  withColor,
  withPalette,
  type ColorField,
} from "../utils/looks";

/** Typing / dragging bursts collapse into one write. */
const SAVE_DELAY_MS = 300;

class PrefsStore {
  theme = $state<Theme>(stockTheme());
  eqPresets = $state<EqPreset[]>([]);
  easyRoute = $state<EasyRoute>({ on: false, strips: {} });
  loaded = $state(false);
  error = $state<string | null>(null);

  #timer: ReturnType<typeof setTimeout> | undefined;
  #saving = false;
  #again = false;

  async init(): Promise<void> {
    try {
      const p = await ipc.getUiPrefs();
      this.theme = normalizeTheme(p.theme);
      this.eqPresets = p.eqPresets ?? [];
      this.easyRoute = { on: p.easyRoute?.on === true, strips: { ...(p.easyRoute?.strips ?? {}) } };
      applyTheme(this.theme);
    } catch (e) {
      // The mixer works without them; the stock look stays.
      this.error = String(e);
    }
    this.loaded = true;
    // A window parked in the tray never unloads, so flush whenever it hides.
    document.addEventListener("visibilitychange", () => document.hidden && this.flush());
  }

  // ---- colours -------------------------------------------------------------
  // `key` is a column (utils/looks.ts `columnKey`) or null for every column.

  /** The 75 lights shown for `key`: its own palette, else the app-wide one,
   *  else the stock blend. */
  ledsFor(key: string | null): string[] {
    return ensurePalette(lookOf(this.theme, key).ledColors, stockPalette());
  }

  setColor(key: string | null, field: ColorField, hex: string | null): void {
    this.theme = withColor(this.theme, key, field, hex);
    this.#themeChanged();
  }

  /** Set several fields to one colour as one change (the one BUTTONS colour). */
  setColors(key: string | null, fields: readonly ColorField[], hex: string | null): void {
    let t = this.theme;
    for (const f of fields) t = withColor(t, key, f, hex);
    if (t === this.theme) return;
    this.theme = t;
    this.#themeChanged();
  }

  /** Use `colors` (75 of them) on the meters of `key`. The stock palette is
   *  stored as "none set" app-wide, so the stock look stays the stock look if
   *  the defaults ever change; a column stores whatever it was given. */
  setLeds(key: string | null, colors: readonly string[]): void {
    const full = ensurePalette(colors, this.ledsFor(key));
    const stored = key === null && samePalette(full, stockPalette()) ? [] : [...full];
    this.theme = withPalette(this.theme, key, stored);
    this.#themeChanged();
  }

  /** Unset `fields` (and the meter lights when `palette`) for `key`: back to
   *  stock app-wide, back to the app-wide colours for a column. */
  reset(key: string | null, fields: readonly ColorField[], palette = false): void {
    this.theme = cleared(this.theme, key, fields, palette);
    this.#themeChanged();
  }

  /** The Colors panel's RESET (chapter 60 §7.8): unset every app-wide colour
   *  (all nine single colours and the meter palette) and put the two meter
   *  brushes back to `bottom` and `top`, as one change: one write, one update
   *  of the mixer. No column's own colours are touched. */
  resetAllColors(bottom: string, top: string): void {
    const unset = cleared(this.theme, null, COLOR_FIELDS, true);
    this.theme = { ...unset, meterBottom: normalizeHex(bottom), meterTop: normalizeHex(top), mainColor: null, mainDim: null };
    this.#themeChanged();
  }

  /** The MAIN APP colour (chapter 50 §1.9): app-wide only; `null` unsets it. */
  setMainColor(hex: string | null): void {
    const next = hex === null ? null : normalizeHex(hex);
    if ((this.theme.mainColor ?? null) === next) return;
    this.theme = { ...this.theme, mainColor: next };
    this.#themeChanged();
  }

  /** How far every coloured piece is dimmed, 0 to 1. Kept as given, 0
   *  included: unset is the stock dim (`DIM_DEFAULT`), so not dimmed at all
   *  has to be written down. Only RESET unsets it. */
  setMainDim(dim: number): void {
    const next = Number.isFinite(dim) ? Math.min(1, Math.max(0, Math.round(dim * 100) / 100)) : 0;
    if ((this.theme.mainDim ?? null) === next) return;
    this.theme = { ...this.theme, mainDim: next };
    this.#themeChanged();
  }

  /** Remember the Colors panel's meter brushes (no effect on the mixer). */
  setBrushes(bottom: string, top: string): void {
    if (this.theme.meterBottom === bottom && this.theme.meterTop === top) return;
    this.theme = { ...this.theme, meterBottom: normalizeHex(bottom), meterTop: normalizeHex(top) };
    this.#queueSave();
  }

  /** A column was renamed: its colours follow it (copied, with `keep`, when
   *  another column still goes by the old name). */
  renameColumn(from: string, to: string, keep = false): void {
    this.#renameKeys(from, to, keep);
    const next = renameColumnLook(this.theme, from, to, keep);
    if (next === this.theme) return;
    this.theme = next;
    this.#themeChanged();
  }

  #themeChanged(): void {
    applyTheme(this.theme);
    this.#queueSave();
  }

  // ---- Easy route ----------------------------------------------------------

  setEasyRoute(on: boolean): void {
    if (this.easyRoute.on === on) return;
    this.easyRoute = { ...this.easyRoute, on };
    this.#queueSave();
  }

  /** The keys of input column `column` (`in:<label>`). */
  keysOf(column: string): StripKeys | undefined {
    return this.easyRoute.strips[column];
  }

  setKeys(column: string, patch: Partial<StripKeys>): void {
    const strips = { ...this.easyRoute.strips };
    const next = patchKeys(strips[column], patch);
    if (next) strips[column] = next;
    else delete strips[column];
    this.easyRoute = { ...this.easyRoute, strips };
    this.#queueSave();
  }

  /** The keys follow a renamed column like its colours do. */
  #renameKeys(from: string, to: string, keep: boolean): void {
    const k = this.easyRoute.strips[from];
    if (!k || from === to) return;
    const strips = { ...this.easyRoute.strips, [to]: k };
    if (!keep) delete strips[from];
    this.easyRoute = { ...this.easyRoute, strips };
    this.#queueSave();
  }

  // ---- EQ presets ----------------------------------------------------------

  /** Save `bands` as `name` (updating a preset of that name). False if refused. */
  saveEqPreset(name: string, bands: EqBand[]): boolean {
    const next = savePreset(this.eqPresets, name, bands);
    if (!next) return false;
    this.eqPresets = next;
    this.#queueSave();
    return true;
  }

  renameEqPreset(from: string, to: string): boolean {
    const next = renamePreset(this.eqPresets, from, to);
    if (!next) return false;
    this.eqPresets = next;
    this.#queueSave();
    return true;
  }

  deleteEqPreset(name: string): void {
    this.eqPresets = removePreset(this.eqPresets, name);
    this.#queueSave();
  }

  // ---- saving --------------------------------------------------------------

  #queueSave(): void {
    clearTimeout(this.#timer);
    this.#timer = setTimeout(() => void this.#write(), SAVE_DELAY_MS);
  }

  /** Write now, skipping the delay (the window is hiding). */
  flush(): void {
    if (this.#timer === undefined) return;
    clearTimeout(this.#timer);
    void this.#write();
  }

  /** One write at a time, newest state last: a save that arrives while one is
   *  in flight waits for it, so writes can never land out of order. */
  async #write(): Promise<void> {
    this.#timer = undefined;
    if (this.#saving) {
      this.#again = true;
      return;
    }
    this.#saving = true;
    try {
      const prefs: UiPrefs = $state.snapshot({ theme: this.theme, eqPresets: this.eqPresets, easyRoute: this.easyRoute });
      await ipc.setUiPrefs(prefs);
      this.error = null;
    } catch (e) {
      this.error = String(e);
    } finally {
      this.#saving = false;
    }
    if (this.#again) {
      this.#again = false;
      void this.#write();
    }
  }
}

export const prefs = new PrefsStore();
