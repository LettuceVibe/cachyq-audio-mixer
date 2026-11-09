/** The profile menu's save box: which buttons the typed name allows
 *  (chapter 30 §5.7; chapter 90 I-07). */
import { validProfileName } from "./profiles";

export interface SaveBoxState {
  save: boolean;
  newFull: boolean;
  newMini: boolean;
}

/** True when `name` equals an existing profile (the open one included)
 *  ignoring case. */
export function nameTaken(name: string, profiles: string[], open: string): boolean {
  const lower = name.toLowerCase();
  return [...profiles, open].some((p) => p.toLowerCase() === lower);
}

/** Whether the typed name can be used for a new profile (never trimmed:
 *  surrounding blanks make it invalid, as the engine's rule says). */
export function usableNewName(typed: string, profiles: string[], open: string): boolean {
  return validProfileName(typed) && !nameTaken(typed, profiles, open);
}

export function saveBoxState(typed: string, profiles: string[], open: string): SaveBoxState {
  if (typed === "") return { save: false, newFull: true, newMini: true };
  const ok = usableNewName(typed, profiles, open);
  return { save: ok, newFull: ok, newMini: ok };
}
