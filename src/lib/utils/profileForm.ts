/** The profile menu's save box: which buttons the typed name allows
 *  (chapter 30 §5.7; chapter 90 I-07). */
import { todo } from "../todo";

export interface SaveBoxState {
  save: boolean;
  newFull: boolean;
  newMini: boolean;
}

export function saveBoxState(_typed: string, _profiles: string[], _open: string): SaveBoxState {
  return todo("saveBoxState");
}
