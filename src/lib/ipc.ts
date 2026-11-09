/** The one gateway to the backend: the desktop shell when running inside it,
 *  otherwise the simulated backend (chapter 30 §9). */
import type { Backend } from "./backend";
import { todo } from "./todo";

/** True only inside the desktop shell; evaluated once. */
export const IS_TAURI: boolean = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

/** B1 scaffold: every operation rejects until B4 wires the shell and the mock. */
function unwired(): Backend {
  return new Proxy({} as Backend, {
    get: (_target, name) => () => Promise.reject(new Error(`not implemented: ipc.${String(name)}`)),
  });
}

/** The backend the shell offers (Tauri commands and events). */
export function shellBackend(): Backend {
  return todo("shell backend (chapter 30 §7.2)");
}

export const ipc: Backend = unwired();
