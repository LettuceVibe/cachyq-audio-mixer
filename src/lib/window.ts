/** The frameless window's controls (chapter 60 §5.3; chapter 50 §5.13).
 *  Outside the shell they do nothing. */
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { LogicalSize, getCurrentWindow } from "@tauri-apps/api/window";
import { APP } from "./product";
import { IS_TAURI } from "./ipc";
import { NOT_TILED, marginsFor, restoredSize, sameTiled, type Margins, type Tiled } from "./utils/grips";
import { ZoomSmoother } from "./utils/zoomSmooth";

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
/** Zoom rises smaller than this are not applied (chapter 50 §3.5); a fall
 *  always is, so what is shown still fits (Mini zooms in thousandths). */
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

/** The shell's command and notice for the tiled edges (chapter 30 §7.2, §7.16). */
export const TILED_COMMAND = "get_window_tiled";
export const TILED_EVENT = "window-tiled";

const asTiled = (v: unknown): Tiled => {
  const o = (typeof v === "object" && v !== null ? v : {}) as Record<string, unknown>;
  return { top: o.top === true, right: o.right === true, bottom: o.bottom === true, left: o.left === true };
};

/** Reports which edges the desktop has tiled (chapter 60 §5.3): subscribes to
 *  the shell's notice first, then asks once (four `false` if that fails), then
 *  follows the notices; never calls back twice in a row with the same value.
 *  Outside the shell it never calls back. */
export async function watchTiled(cb: (tiled: Tiled) => void): Promise<() => void> {
  if (!IS_TAURI) return () => {};
  let last: Tiled | null = null;
  const report = (t: Tiled) => {
    if (last && sameTiled(last, t)) return;
    last = t;
    cb(t);
  };
  let asked = false;
  const early: Tiled[] = [];
  let stop: () => void = () => {};
  try {
    stop = await listen<unknown>(TILED_EVENT, (e) => {
      const t = asTiled(e.payload);
      if (asked) report(t);
      else early.push(t);
    });
  } catch {
    // No notices: the answer below still counts.
  }
  let answer: Tiled;
  try {
    answer = asTiled(await invoke<unknown>(TILED_COMMAND));
  } catch {
    answer = { ...NOT_TILED };
  }
  asked = true;
  report(answer);
  // A notice that arrived while asking is newer than the answer.
  for (const t of early) report(t);
  return stop;
}

// ---- the outer margins (chapter 50 §2) -------------------------------------------

/** Whether the shell's maximise watcher last said "maximised". Until it first
 *  reports, the window is assumed not maximised (the app never starts maximised). */
let maximizedNow = false;
/** What the tiled watcher last said; no edge until it first reports. */
let tiledNow: Tiled = { ...NOT_TILED };

/** The root passes on what `watchMaximized` reports, so the margins follow it. */
export function noteMaximized(maximized: boolean): void {
  maximizedNow = maximized;
}
/** The root passes on what `watchTiled` reports, so the margins follow it. */
export function noteTiled(tiled: Tiled): void {
  tiledNow = { ...tiled };
}

/** The four margins in force: 6 px on an untiled edge, 0 on a tiled one, and
 *  0 everywhere while maximised and outside the shell. */
export function outerMargins(): Margins {
  return marginsFor(maximizedNow, IS_TAURI, tiledNow);
}

/** How far the mixer area reaches, in CSS px from the page's top-left corner:
 *  the page's inner size less the right and bottom margins in force, so
 *  (W − 6, H − 6) while not maximised or tiled inside the shell, (W, H)
 *  otherwise, and for example (W − 6, H) tiled to the left half. Not the mixer
 *  area's size: the rack compares card edges measured from the page's corner
 *  with these numbers (chapter 50 §3.5, §3.6). */
export async function logicalWindowSize(): Promise<{ width: number; height: number }> {
  if (typeof window === "undefined") return { width: 0, height: 0 };
  const m = outerMargins();
  return { width: window.innerWidth - m.right, height: window.innerHeight - m.bottom };
}

let appliedZoom = 1;
let smoother: ZoomSmoother | null = null;

/** The value last written to the zoom property, by setUiZoom or a frame. */
let writtenZoom = 1;

function writeZoom(zoom: number): void {
  writtenZoom = zoom;
  document.documentElement.style.setProperty(ZOOM_PROPERTY, String(zoom));
}

/** The smoother of chapter 50 §3.5, made on first use where animation frames
 *  exist; elsewhere (no frames) the zoom is written directly. */
function zoomSmoother(): ZoomSmoother | null {
  if (smoother || typeof requestAnimationFrame !== "function" || typeof window === "undefined") return smoother;
  smoother = new ZoomSmoother({
    write: writeZoom,
    frame: (cb) => void requestAnimationFrame(cb),
    size: () => ({ width: window.innerWidth, height: window.innerHeight }),
  });
  // Frames are paused while hidden: shown again, the first frame shows the
  // rack's last value at once.
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") smoother?.reset();
    else smoother?.hide();
  });
  window.addEventListener("resize", () => smoother?.nudge());
  return smoother;
}

/** The rack's zoom (chapter 50 §3.5): written at once so its overflow
 *  correction measures the layout for it; what is shown follows once per
 *  frame, direction-locked, with hysteresis and a 120 ms ease-out. */
export async function setUiZoom(zoom: number): Promise<void> {
  if (typeof document === "undefined" || !Number.isFinite(zoom)) return;
  if (zoom === writtenZoom || (zoom > writtenZoom && zoom - writtenZoom < ZOOM_DEAD_BAND)) return;
  appliedZoom = zoom;
  const s = zoomSmoother();
  if (s) s.request(zoom);
  else writeZoom(zoom);
}

/** The zoom last shown (1 until the first change). */
export function currentUiZoom(): number {
  return smoother?.shown() ?? appliedZoom;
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
// ---- minimum size by layout (owner request, 2026-11-12) -------------------------

/** The window minimum of tauri.conf.json: mixer 320 × 240 plus the 6 px margin. */
export const WINDOW_MIN = { width: 332, height: 252 } as const;
/** In Mini mode the mixer is never smaller than this. The height is the one
 *  the owner picked in the preview ("this current height ... is as small as it
 *  can get", 2026-11-12); the width is their window's mixer width when they
 *  asked to "make this the smallest it will go in the mini mode" (2026-11-17,
 *  read from KWin: 484 × 357). */
export const MINI_MIN_MIXER = { width: 484, height: 357 } as const;
/** In the full layout the mixer is never smaller than this: the preview's
 *  size the owner picked ("as small as it'll go in full profile mode",
 *  2026-11-12). */
export const FULL_MIN_MIXER = { width: 637, height: 274 } as const;
/** The window's margin around the mixer (6 px on each side). */
const MARGIN_X = 12;
const MARGIN_Y = 12;

/** The window minimum for the layout: each layout has its own mixer minimum,
 *  plus the margin. */
export function minWindowSize(mini: boolean): { width: number; height: number } {
  const mixer = mini ? MINI_MIN_MIXER : FULL_MIN_MIXER;
  return { width: mixer.width + MARGIN_X, height: mixer.height + MARGIN_Y };
}

/** Apply the minimum for the layout. A window smaller than a new minimum is
 *  made larger, so the minimum holds at once. */
export async function applyMinSize(mini: boolean): Promise<void> {
  if (!IS_TAURI) return;
  const min = minWindowSize(mini);
  const win = getCurrentWindow();
  await win.setMinSize(new LogicalSize(min.width, min.height));
  const scale = await win.scaleFactor();
  const now = (await win.innerSize()).toLogical(scale);
  if (!(await win.isMaximized()) && (now.height < min.height || now.width < min.width)) {
    await win.setSize(new LogicalSize(Math.max(now.width, min.width), Math.max(now.height, min.height)));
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
 *  been still for 400 ms after a resize and is neither maximised nor tiled
 *  (a tiled window's size is the desktop's; chapter 50 §5.13). */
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
        if (tiledNow.top || tiledNow.right || tiledNow.bottom || tiledNow.left) return;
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
