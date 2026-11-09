/** Where an anchored dropdown opens, so every option is visible whenever the
 *  window has room for it: below the anchor if the whole list fits there,
 *  else above if it fits there, else on the roomier side with the list
 *  scrolling — the only case that scrolls (a window too short, e.g. pushed
 *  against the bottom of the screen). Horizontally it flips to the anchor's
 *  right edge when it would run off the window.
 *
 *  Pure: all values in on-screen px; the caller converts to layout px (the
 *  UI may be zoomed by a transform). */
export interface Placement {
  /** Open upward (menu's bottom edge on the anchor's top). */
  up: boolean;
  /** Align the menu's right edge with the anchor's. */
  right: boolean;
  /** On-screen max height when the list must scroll, else null. */
  maxHeight: number | null;
}

export const MENU_MARGIN = 4;

export function placeMenu(
  anchor: { top: number; bottom: number; left: number; right: number },
  menu: { width: number; height: number },
  view: { width: number; height: number },
  gap = 2,
): Placement {
  const below = view.height - anchor.bottom - gap - MENU_MARGIN;
  const above = anchor.top - gap - MENU_MARGIN;
  let up = false;
  let maxHeight: number | null = null;
  if (menu.height > below) {
    if (menu.height <= above) up = true;
    else {
      up = above > below;
      maxHeight = Math.max(0, up ? above : below);
    }
  }
  const right = anchor.left + menu.width > view.width - MENU_MARGIN && anchor.right - menu.width >= MENU_MARGIN;
  return { up, right, maxHeight };
}

/** Apply `placeMenu` to a rendered, absolutely positioned menu whose offset
 *  parent is the anchor's wrapper. */
export function applyPlacement(anchor: HTMLElement, menu: HTMLElement, gap = 2): void {
  // Measure the natural size first.
  menu.style.maxHeight = "none";
  menu.style.overflowY = "visible";
  const a = anchor.getBoundingClientRect();
  const m = menu.getBoundingClientRect();
  // On-screen px per layout px (the UI may be scaled by a transform).
  const scale = menu.offsetHeight > 0 ? m.height / menu.offsetHeight : 1;
  const p = placeMenu(a, { width: m.width, height: m.height }, { width: innerWidth, height: innerHeight }, gap * scale);
  menu.style.top = p.up ? "auto" : `calc(100% + ${gap}px)`;
  menu.style.bottom = p.up ? `calc(100% + ${gap}px)` : "auto";
  menu.style.left = p.right ? "auto" : "0";
  menu.style.right = p.right ? "0" : "auto";
  if (p.maxHeight !== null) {
    menu.style.maxHeight = `${Math.floor(p.maxHeight / scale)}px`;
    menu.style.overflowY = "auto";
  }
}
