/** The frameless window's controls (chapter 60 §5.3). Outside the shell they
 *  do nothing. */
import { todo } from "./todo";

export type ResizeEdge =
  | "North"
  | "South"
  | "East"
  | "West"
  | "NorthEast"
  | "NorthWest"
  | "SouthEast"
  | "SouthWest";

export async function startResizeDragging(_edge: ResizeEdge): Promise<void> {
  todo("startResizeDragging");
}

export async function watchMaximized(_cb: (maximized: boolean) => void): Promise<() => void> {
  return todo("watchMaximized");
}

export async function logicalWindowSize(): Promise<{ width: number; height: number }> {
  return todo("logicalWindowSize");
}

export async function setUiZoom(_zoom: number): Promise<void> {
  todo("setUiZoom");
}
