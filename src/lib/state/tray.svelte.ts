/** Whether the shell shows a tray icon (chapter 30 §7.4; owner request,
 *  2026-12-19). Without one, the close button minimises and the gear menu
 *  offers Quit (chapter 10 §10, chapter 30 §7.5). Outside the shell (the
 *  browser preview) there is always taken to be a tray. */
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { IS_TAURI } from "../ipc";

export const TRAY_EVENT = "tray";

export const tray = $state({ present: true });

/** Follows the shell's tray notice; returns the stop. */
export function watchTray(): () => void {
  if (!IS_TAURI) return () => {};
  let stop: (() => void) | undefined;
  let stopped = false;
  void (async () => {
    try {
      const un = await listen<unknown>(TRAY_EVENT, (e) => {
        tray.present = (e.payload as { present?: unknown } | null)?.present === true;
      });
      if (stopped) un();
      else stop = un;
      tray.present = (await invoke<unknown>("get_tray")) === true;
    } catch {
      // An older shell: it always had a tray.
    }
  })();
  return () => {
    stopped = true;
    stop?.();
  };
}

/** Quits as the tray's Quit does (offered only without a tray). */
export async function quitApp(): Promise<void> {
  if (IS_TAURI) await invoke("quit");
}
