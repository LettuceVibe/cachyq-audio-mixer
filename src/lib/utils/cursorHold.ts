/** Puts the cursor back after a locked knob turn. WebView2 hides the cursor
 *  under Pointer Lock but lets it keep moving, so it would reappear far from
 *  where the turn began. The shell notes the place when the press begins and
 *  sets it back once the lock has ended (Windows only; elsewhere both calls
 *  do nothing). Fire and forget: a failure just leaves the cursor where it is. */
import { invoke } from "@tauri-apps/api/core";
import { IS_TAURI } from "../ipc";

/** Windows only: the other platforms keep a locked pointer still themselves. */
export const IS_WINDOWS: boolean = typeof navigator !== "undefined" && /Windows/i.test(navigator.userAgent);

const send = (cmd: string) => {
  if (!IS_TAURI || !IS_WINDOWS) return;
  invoke(cmd).catch(() => {});
};

export const noteCursor = () => send("note_cursor");
/** Pins the cursor where it was noted; the lock must be reading raw movement. */
export const clipCursor = () => send("clip_cursor");

/** Call after the lock is released; `wasLocked` says whether it was held. */
export function restoreCursor(wasLocked: boolean, doc: Document = document): void {
  send("unclip_cursor");
  if (!wasLocked) return;
  let done = false;
  const go = () => {
    if (done) return;
    done = true;
    doc.removeEventListener("pointerlockchange", go);
    send("restore_cursor");
  };
  if (doc.pointerLockElement == null) return go();
  // The browser may move the cursor itself as the lock ends: set it back after.
  doc.addEventListener("pointerlockchange", go);
  setTimeout(go, 200);
}
