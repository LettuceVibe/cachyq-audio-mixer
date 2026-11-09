/** The frameless window's controls (chapter 60 §5.3). Outside the shell they
 *  do nothing. */
import { getCurrentWindow } from "@tauri-apps/api/window";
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
