/** The frameless window's controls (chapter 60 §5.3; chapter 50 §5.13).
 *  Outside the shell they do nothing. */
import { invoke } from "@tauri-apps/api/core";
import { LogicalSize, getCurrentWindow } from "@tauri-apps/api/window";
import { APP } from "./product";
import { IS_TAURI } from "./ipc";
import { marginFor, restoredSize } from "./utils/grips";

export type ResizeEdge =
  | "North"
  | "South"
  | "East"
  | "West"
  | "NorthEast"
  | "NorthWest"
  | "SouthEast"
  | "SouthWest";

/** The custom property on the document root that scales the zoom root. */
export const ZOOM_PROPERTY = "--ui-zoom";
/** Zoom changes smaller than this are not applied (chapter 50 §3.5). */
const ZOOM_DEAD_BAND = 0.005;

export async function startResizeDragging(edge: ResizeEdge): Promise<void> {
  if (!IS_TAURI) return;
  await getCurrentWindow().startResizeDragging(edge);
}

export async function watchMaximized(cb: (maximized: boolean) => void): Promise<() => void> {
  if (!IS_TAURI) return () => {};
  const win = getCurrentWindow();
  cb(await win.isMaximized());
  return win.onResized(async () => {
    cb(await win.isMaximized());
  });
}

// ---- the outer margin (chapter 50 §2) --------------------------------------------

/** Whether the shell's maximise watcher last said "maximised". Until it first
 *  reports, the window is assumed not maximised (the app never starts maximised). */
let maximizedNow = false;

/** The root passes on what `watchMaximized` reports, so the margin follows it. */
export function noteMaximized(maximized: boolean): void {
  maximizedNow = maximized;
}

/** The outer margin M in force: 4 px, or 0 while maximised and outside the shell. */
export function outerMargin(): number {
  return marginFor(maximizedNow, IS_TAURI);
}

/** How far the mixer area reaches, in CSS px from the page's top-left corner:
 *  the page's inner size less the outer margin in force, so (W − 4, H − 4)
 *  while not maximised inside the shell and (W, H) otherwise. Not the mixer
 *  area's size (W − 2M, H − 2M): the rack compares card edges measured from
 *  the page's corner with these numbers (chapter 50 §3.5, §3.6). */
export async function logicalWindowSize(): Promise<{ width: number; height: number }> {
  if (typeof window === "undefined") return { width: 0, height: 0 };
  const m = outerMargin();
  return { width: window.innerWidth - m, height: window.innerHeight - m };
}

let appliedZoom = 1;

export async function setUiZoom(zoom: number): Promise<void> {
  if (typeof document === "undefined" || !Number.isFinite(zoom)) return;
  if (Math.abs(zoom - appliedZoom) < ZOOM_DEAD_BAND) return;
  appliedZoom = zoom;
  document.documentElement.style.setProperty(ZOOM_PROPERTY, String(zoom));
}

/** The zoom last applied (1 until the first change). */
export function currentUiZoom(): number {
  return appliedZoom;
}

// ---- the title bar's buttons and surface ----------------------------------------

/** Asks the compositor to start moving the window. This is the *fallback* of
 *  the top-bar move: the shell's own press handler does the move when it can
 *  (chapter 30 §7.15). */
export async function startWindowDrag(): Promise<void> {
  if (IS_TAURI) await getCurrentWindow().startDragging();
}

/** The shell's command that stores the move-handle flag (chapter 30 §7.2). */
export const MOVE_HANDLE_COMMAND = "set_window_move_handle";
/** The value last sent; the shell's flag starts `false`. */
let moveHandleSent = false;

/** Tells the shell whether the pointer is over the top bar's bare surface
 *  (chapter 50 §5.13). Fire-and-forget: returns at once, ignores the answer
 *  and any error, never throws. Sends only when the value differs from the
 *  last one sent, so a pointer sweeping across the bar costs two commands.
 *  Does nothing outside the shell. */
export function setMoveHandle(over: boolean): void {
  if (!IS_TAURI || over === moveHandleSent) return;
  moveHandleSent = over;
  try {
    invoke(MOVE_HANDLE_COMMAND, { over }).catch(() => undefined);
  } catch {
    // Nothing to do: the page's own move request still works.
  }
}
export async function toggleMaximize(): Promise<void> {
  if (IS_TAURI) await getCurrentWindow().toggleMaximize();
}
export async function minimizeWindow(): Promise<void> {
  if (IS_TAURI) await getCurrentWindow().minimize();
}
/** The close button: the shell hides the window to the tray. */
export async function closeWindow(): Promise<void> {
  if (IS_TAURI) await getCurrentWindow().close();
}

// ---- remembered size (chapter 50 §5.13): the window's, margin included ----------------

const SIZE_KEY = `${APP}.windowSize`;
const SIZE_SETTLE_MS = 400;

function storage(): Storage | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}

/** Applies the stored size, then stores the size whenever the window has
 *  been still for 400 ms after a resize and is not maximised. */
export async function rememberWindowSize(): Promise<void> {
  if (!IS_TAURI) return;
  const win = getCurrentWindow();
  try {
    // The window's size, margin included; raised to the window minimum.
    const size = restoredSize(JSON.parse(storage()?.getItem(SIZE_KEY) ?? "null"));
    if (size) await win.setSize(new LogicalSize(size.width, size.height));
  } catch {
    // A broken record or a refused resize: keep the default size.
  }
  let timer: ReturnType<typeof setTimeout> | null = null;
  await win.onResized(() => {
    if (timer) clearTimeout(timer);
    timer = setTimeout(async () => {
      try {
        if (await win.isMaximized()) return;
        const scale = await win.scaleFactor();
        const size = await win.innerSize();
        const width = Math.round(size.width / scale);
        const height = Math.round(size.height / scale);
        storage()?.setItem(SIZE_KEY, JSON.stringify({ width, height }));
      } catch {
        // Storage errors are ignored.
      }
    }, SIZE_SETTLE_MS);
  });
}
