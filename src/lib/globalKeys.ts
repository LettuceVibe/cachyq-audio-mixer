/** The Easy route keys while another app has the focus (owner request,
 *  2026-11-12): the shell reads them from the keyboard devices (no key is
 *  taken from other apps) and reports each press and release. Outside the
 *  shell, or when it cannot read the devices, nothing is reported and the
 *  in-window keys do the work. */
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { IS_TAURI } from "./ipc";

export const GLOBAL_KEY_EVENT = "global-key";
export const GLOBAL_KEYS_EVENT = "global-keys";
export const GLOBAL_KEYS_COMMAND = "get_global_keys";

/** Whether the shell reads the keys (`portal`, the earlier name), and the
 *  shortcut ids it watches. */
export interface GlobalStatus {
  portal: boolean;
  bound: string[];
}

export function asStatus(v: unknown): GlobalStatus {
  const o = (v ?? {}) as Partial<GlobalStatus>;
  return { portal: o.portal === true, bound: Array.isArray(o.bound) ? o.bound.filter((b) => typeof b === "string") : [] };
}

export interface GlobalHandlers {
  key: (id: string, down: boolean) => void;
  status: (s: GlobalStatus) => void;
}

/** Follows the shell's reports; returns the stop. */
export async function watchGlobalKeys(h: GlobalHandlers): Promise<() => void> {
  if (!IS_TAURI) return () => {};
  const stops: Array<() => void> = [];
  try {
    stops.push(
      await listen<unknown>(GLOBAL_KEY_EVENT, (e) => {
        const p = (e.payload ?? {}) as { id?: unknown; down?: unknown };
        if (typeof p.id === "string") h.key(p.id, p.down === true);
      }),
    );
    stops.push(await listen<unknown>(GLOBAL_KEYS_EVENT, (e) => h.status(asStatus(e.payload))));
    h.status(asStatus(await invoke<unknown>(GLOBAL_KEYS_COMMAND)));
  } catch {
    // An older shell: the in-window keys only.
  }
  return () => stops.forEach((s) => s());
}
