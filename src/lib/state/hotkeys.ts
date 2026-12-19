/** The MUTE and SOLO keys bound in Easy route (owner request, 2026-11-12).
 *  Where the shell reads the keyboard devices (src-tauri/src/global_keys.rs),
 *  they act whatever window has the focus, through the shell's reports, and
 *  still reach that window; otherwise they act while the mixer's window has
 *  the keyboard focus, in either view. Keys typed into a text field are left alone, and so
 *  is every key while a BIND is waiting for its key. */
import { watchGlobalKeys } from "../globalKeys";
import { actionsFor, keyName, keyResult, parseShortcutId, shortcutId } from "../utils/easyRoute";
import { columnKey } from "../utils/looks";
import { mixer } from "./mixer.svelte";
import { prefs } from "./prefs.svelte";

/** Set while a BIND button is waiting for a key. */
export const binding = { active: false };

/** Hold actions whose key is down, by key code, so the release ends them
 *  even when a modifier went up first. */
const held = new Map<string, Array<{ column: string; control: "mute" | "solo" }>>();

/** Shortcut ids the shell watches on the keyboard devices: the in-window listener leaves
 *  those controls alone, so a press is not counted twice. */
let portalBound = new Set<string>();
/** Hold controls whose key, reported by the shell, is down, by shortcut id. */
const globalHeld = new Set<string>();

function typing(t: EventTarget | null): boolean {
  const el = t as HTMLElement | null;
  return !!el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.isContentEditable === true);
}

function apply(column: string, control: "mute" | "solo", hold: boolean, down: boolean): void {
  for (const s of mixer.strips) {
    if (columnKey("strip", s.label) !== column) continue;
    const now = control === "mute" ? s.mute : s.solo;
    const next = keyResult(hold, down, now);
    if (next === undefined || next === now) continue;
    if (control === "mute") mixer.setMute({ strip: s.id }, next);
    else mixer.setSolo(s.id, next);
  }
}

function onKeyDown(e: KeyboardEvent): void {
  if (binding.active || e.repeat || typing(e.target)) return;
  const name = keyName(e);
  if (!name) return;
  const actions = actionsFor(prefs.easyRoute.strips, name).filter((a) => !portalBound.has(shortcutId(a.control, name, a.column)));
  if (actions.length === 0) return;
  e.preventDefault();
  for (const a of actions) {
    apply(a.column, a.control, a.hold, true);
    if (a.hold) {
      const list = held.get(e.code) ?? [];
      list.push({ column: a.column, control: a.control });
      held.set(e.code, list);
    }
  }
}

function release(code: string): void {
  const list = held.get(code);
  if (!list) return;
  held.delete(code);
  for (const a of list) apply(a.column, a.control, true, false);
}

function onKeyUp(e: KeyboardEvent): void {
  if (held.has(e.code)) {
    e.preventDefault();
    release(e.code);
  }
}

/** The window lost the focus: a held key's release will never arrive. */
function onBlur(): void {
  for (const code of [...held.keys()]) release(code);
}

/** A key the shell watches went down or up. A toggle acts on the press only; a hold
 *  is on from the press to the release. */
export function onGlobalKey(id: string, down: boolean): void {
  const c = parseShortcutId(id);
  if (!c) return;
  if (!down) {
    if (globalHeld.delete(id)) apply(c.column, c.control, true, false);
    return;
  }
  if (binding.active) return;
  // Typing into one of the mixer's own fields: the key is text there.
  if (typeof document !== "undefined" && document.hasFocus() && typing(document.activeElement)) return;
  const k = prefs.easyRoute.strips[c.column];
  const key = c.control === "mute" ? k?.muteKey : k?.soloKey;
  // A shortcut left from an older bind of this control does nothing.
  if (!k || !key || key !== c.key) return;
  const hold = c.control === "mute" ? k.muteHold : k.soloHold;
  apply(c.column, c.control, hold, true);
  if (hold) globalHeld.add(id);
}

/** Start listening; returns the stop. */
export function startHotkeys(): () => void {
  window.addEventListener("keydown", onKeyDown);
  window.addEventListener("keyup", onKeyUp);
  window.addEventListener("blur", onBlur);
  let stopped = false;
  let stopGlobal: () => void = () => {};
  void watchGlobalKeys({
    key: onGlobalKey,
    status: (s) => {
      portalBound = new Set(s.portal ? s.bound : []);
    },
  }).then((stop) => {
    if (stopped) stop();
    else stopGlobal = stop;
  });
  return () => {
    stopped = true;
    stopGlobal();
    window.removeEventListener("keydown", onKeyDown);
    window.removeEventListener("keyup", onKeyUp);
    window.removeEventListener("blur", onBlur);
    held.clear();
    globalHeld.clear();
    portalBound = new Set();
  };
}
