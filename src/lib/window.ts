/** The frameless window's controls (chapter 60 §5.3; chapter 50 §5.13).
 *  Outside the shell they do nothing. */
import { LogicalSize, getCurrentWindow } from "@tauri-apps/api/window";
import { APP } from "./product";
import { IS_TAURI } from "./ipc";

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

export async function logicalWindowSize(): Promise<{ width: number; height: number }> {
  if (typeof window === "undefined") return { width: 0, height: 0 };
  return { width: window.innerWidth, height: window.innerHeight };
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

/** Asks the compositor to start moving the window. */
export async function startWindowDrag(): Promise<void> {
  if (IS_TAURI) await getCurrentWindow().startDragging();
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

// ---- remembered size (chapter 50 §5.13) ------------------------------------------------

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
    const saved = JSON.parse(storage()?.getItem(SIZE_KEY) ?? "null") as { width?: number; height?: number } | null;
    if (saved && Number(saved.width) > 0 && Number(saved.height) > 0) {
      await win.setSize(new LogicalSize(Number(saved.width), Number(saved.height)));
    }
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
