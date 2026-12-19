/** The Easy route view's pure parts (owner request, 2026-11-12): which port a
 *  bus plugs into, key names for BIND, and what a key press does. */
import type { BusId, StripKeys } from "../types";
import { kindOf } from "./buses";

/** A strip's two connectors: SOUND OUT feeds the A buses (hardware outs),
 *  MIC IN the B buses (virtual mics). */
export type Port = "out" | "mic";
export const portOf = (bus: BusId): Port => (kindOf(bus) === "A" ? "out" : "mic");

export const STOCK_KEYS: StripKeys = { muteHold: false, soloHold: false, muteKey: null, soloKey: null };

/** Keys that are only modifiers: pressed alone they do not finish a bind. */
const MODIFIER_CODES = new Set([
  "ControlLeft",
  "ControlRight",
  "AltLeft",
  "AltRight",
  "ShiftLeft",
  "ShiftRight",
  "MetaLeft",
  "MetaRight",
  "OSLeft",
  "OSRight",
  "CapsLock",
  "Fn",
]);

type KeyLike = Pick<KeyboardEvent, "code" | "ctrlKey" | "altKey" | "shiftKey" | "metaKey">;

/** `Ctrl+Alt+Shift+Super+<code>` (modifiers in that order), or null for a
 *  press of a modifier alone or one with no code. The physical code is kept,
 *  so a bind does not change with the keyboard layout or Shift. */
export function keyName(e: KeyLike): string | null {
  if (!e.code || MODIFIER_CODES.has(e.code)) return null;
  const mods = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Super"].filter(Boolean);
  return [...mods, e.code].join("+");
}

/** The key part of a name: `Ctrl+KeyM` → `KeyM`. */
export const keyCode = (name: string): string => name.slice(name.lastIndexOf("+") + 1);

/** How a bound key is shown: `Ctrl+KeyM` → `Ctrl+M`, `Digit1` → `1`,
 *  `Numpad5` → `Num 5`, `ArrowUp` → `Up`. */
export function keyLabel(name: string): string {
  const code = keyCode(name);
  const mods = name.slice(0, name.length - code.length);
  let label = code;
  if (/^Key[A-Z]$/.test(code)) label = code.slice(3);
  else if (/^Digit\d$/.test(code)) label = code.slice(5);
  else if (code.startsWith("Numpad")) label = `Num ${code.slice(6)}`;
  else if (code.startsWith("Arrow")) label = code.slice(5);
  return mods + label;
}

/** What one bound key does to one control. */
export interface KeyAction {
  /** The input column (`in:<label>`). */
  column: string;
  control: "mute" | "solo";
  hold: boolean;
}

/** Every control bound to `name`, in column order. */
export function actionsFor(strips: Record<string, StripKeys>, name: string): KeyAction[] {
  const out: KeyAction[] = [];
  for (const [column, k] of Object.entries(strips)) {
    if (k.muteKey === name) out.push({ column, control: "mute", hold: k.muteHold });
    if (k.soloKey === name) out.push({ column, control: "solo", hold: k.soloHold });
  }
  return out;
}

/** The new value of a control when its key goes down (`down`) or up: a
 *  toggle flips on the press and ignores the release; a hold is on while the
 *  key is down. `undefined` = leave it. */
export function keyResult(hold: boolean, down: boolean, now: boolean): boolean | undefined {
  if (hold) return down;
  return down ? !now : undefined;
}

/** A column's entry with `patch` applied; null when it is back to stock (the
 *  record then drops it). */
export function patchKeys(old: StripKeys | undefined, patch: Partial<StripKeys>): StripKeys | null {
  const next = { ...STOCK_KEYS, ...old, ...patch };
  const stock = !next.muteHold && !next.soloHold && !next.muteKey && !next.soloKey;
  return stock ? null : next;
}

/** The shell's id for a control registered with the desktop portal
 *  (src-tauri/src/global_keys.rs): `mute|KeyN|in:Mic`. The bound key is part
 *  of the id: a desktop keeps the trigger it first stored for an id (KDE
 *  does), so a new key has to be a new shortcut. */
export const shortcutId = (control: "mute" | "solo", key: string, column: string): string =>
  `${control}|${key}|${column}`;

/** The control, key and column of a portal shortcut id, or null for one this
 *  page did not make. Split at the first two `|`: a label may hold one. */
export function parseShortcutId(id: string): { control: "mute" | "solo"; key: string; column: string } | null {
  const a = id.indexOf("|");
  if (a < 0) return null;
  const b = id.indexOf("|", a + 1);
  if (b < 0) return null;
  const control = id.slice(0, a);
  const key = id.slice(a + 1, b);
  const column = id.slice(b + 1);
  if ((control !== "mute" && control !== "solo") || !key || !column.startsWith("in:")) return null;
  return { control, key, column };
}
