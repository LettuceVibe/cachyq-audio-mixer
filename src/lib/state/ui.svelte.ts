/** Interface state that is not mixer state: which panels are open and the shared right-click menu. */

export interface MenuItem {
  label: string;
  action: () => void;
  danger?: boolean;
  /** Destructive: the first click only arms the item and shows this label;
   *  the second click acts. */
  confirm?: string;
  /** Shown greyed out, does nothing (e.g. explains why an action isn't
   *  available here). */
  disabled?: boolean;
}

interface OpenMenu {
  x: number;
  y: number;
  title?: string;
  items: MenuItem[];
}

class UiState {
  /** Strip id whose EQ panel is open, or null. */
  eqStrip = $state<number | null>(null);
  /** Strip id whose dynamics panel is open, or null. */
  dynStrip = $state<number | null>(null);
  /** Strip id whose voice-COLOR pad panel is open, or null. */
  colorStrip = $state<number | null>(null);
  /** The Easy route window is open (owner request, 2026-11-12). */
  easyRouteOpen = $state(false);
  /** The Key binds panel (General settings) is open. */
  keyBindsOpen = $state(false);
  /** The Colors settings panel (knob + meter colours) is open. */
  colorsOpen = $state(false);
  /** Where the Colors panel was left, so it reopens there: tab, swatch, and
   *  the column being coloured (null = all columns). */
  colorsNav = $state<{ tab: "buttons" | "knobs" | "meters" | "main"; target: string; column: string | null }>({
    tab: "buttons",
    target: "buttons",
    column: null,
  });
  /** The right-click menu (rendered once by ContextMenu.svelte), or null. */
  menu = $state<OpenMenu | null>(null);
}

export const ui = new UiState();

/** Open the shared right-click menu at the pointer. Use as an oncontextmenu handler body. */
export function openMenu(e: MouseEvent, items: MenuItem[], title?: string): void {
  e.preventDefault();
  e.stopPropagation();
  if (items.length === 0) return;
  ui.menu = { x: e.clientX, y: e.clientY, title, items };
}
