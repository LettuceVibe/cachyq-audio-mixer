// @vitest-environment jsdom
/** Chapter 90 P-13: the rebuilt root's frame and the rebuilt window module
 *  (chapter 50 §2, §5.13; chapter 60 §5.3), with the shell's window calls
 *  faked underneath (maximise state and its change events, the "get window
 *  tiled" answer and the window-tiled notice, start-resize, start-dragging).
 *  The page's inner size is 1144 × 808.
 *
 *  DOM contract: the mixer layer carries `data-mixer-layer` and its clip is an
 *  `inset(<T>px <R>px <B>px <L>px)`; the zoom root is `.zoomroot`; the margin
 *  dead zone carries `data-deadzone`; every grip carries `data-edge` (its
 *  `ResizeEdge`), its rectangle and its cursor inline; the dead zone and every
 *  grip carry `data-no-drag`. */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createRawSnippet, flushSync, mount, unmount } from "svelte";
import { ui } from "../lib/state/ui.svelte";
import { gripAt, gripRects, mixerArea } from "../lib/utils/grips";
import { logicalWindowSize, noteMaximized, noteTiled } from "../lib/window";
import type { Tiled } from "../lib/utils/grips";
import Frame from "./Frame.svelte";

const shell = vi.hoisted(() => ({
  tauri: true,
  maximized: false,
  resizeHandlers: new Set<() => void>(),
  startResizeDragging: vi.fn(),
  startDragging: vi.fn(),
  /** What "get window tiled" answers, and the window-tiled notice's listeners. */
  tiled: { top: false, right: false, bottom: false, left: false } as Tiled,
  tiledListeners: new Set<(e: { payload: unknown }) => void>(),
  invoke: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (cmd: string) => {
    shell.invoke(cmd);
    if (cmd === "get_window_tiled") return { ...shell.tiled };
    return undefined;
  },
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (event: string, cb: (e: { payload: unknown }) => void) => {
    if (event !== "window-tiled") return () => {};
    shell.tiledListeners.add(cb);
    return () => shell.tiledListeners.delete(cb);
  },
}));

vi.mock("../lib/ipc", async (original) => ({
  ...(await original<typeof import("../lib/ipc")>()),
  get IS_TAURI() {
    return shell.tauri;
  },
}));

vi.mock("@tauri-apps/api/window", () => ({
  LogicalSize: class {
    constructor(
      public width: number,
      public height: number,
    ) {}
  },
  getCurrentWindow: () => ({
    isMaximized: async () => shell.maximized,
    onResized: async (cb: () => void) => {
      shell.resizeHandlers.add(cb);
      return () => shell.resizeHandlers.delete(cb);
    },
    startResizeDragging: async (edge: string) => void shell.startResizeDragging(edge),
    startDragging: async () => void shell.startDragging(),
  }),
}));

const mounted: Array<Record<string, unknown>> = [];
const inner = createRawSnippet(() => ({ render: () => '<div id="inside"></div>' }));
function render(): void {
  mounted.push(mount(Frame, { target: document.body, props: { zoom: inner } }));
  flushSync();
}
const settle = async () => {
  for (let i = 0; i < 4; i++) await Promise.resolve();
  flushSync();
};
/** The shell maximises or restores the window and says so. */
async function shellSays(maximized: boolean) {
  shell.maximized = maximized;
  await Promise.all([...shell.resizeHandlers].map((cb) => (cb as () => unknown)()));
  await settle();
}
/** The shell sees the desktop tile or un-tile the window and says so. */
async function shellTiles(t: Partial<Tiled>) {
  shell.tiled = { top: false, right: false, bottom: false, left: false, ...t };
  for (const cb of [...shell.tiledListeners]) cb({ payload: { ...shell.tiled } });
  await settle();
}
const q = <T extends Element = HTMLElement>(sel: string) => document.querySelector<T>(sel);
const grips = () => [...document.querySelectorAll<HTMLElement>("[data-edge]")];
const press = (el: Element, type: string, init: MouseEventInit = {}) => {
  const ev = new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, ...init });
  el.dispatchEvent(ev);
  flushSync();
  return ev;
};
/** The clip of the mixer layer as the rectangle it leaves, for a W × H page.
 *  The inset has one to four px values, in CSS order (top, right, bottom, left). */
function clipOf(W: number, H: number) {
  const m = /^inset\(([^)]*)\)$/.exec(q("[data-mixer-layer]")!.style.clipPath.trim());
  expect(m, "the layer's clip is an inset").toBeTruthy();
  const v = m![1]!.trim().split(/\s+/).map((x) => {
    expect(x, "each inset value is in px").toMatch(/^\d+(?:\.\d+)?px$/);
    return parseFloat(x);
  });
  const t = v[0]!;
  const r = v[1] ?? t;
  const b = v[2] ?? t;
  const l = v[3] ?? r;
  return { x: l, y: t, width: W - l - r, height: H - t - b };
}

const CURSORS: Record<string, string> = {
  North: "ns-resize",
  South: "ns-resize",
  West: "ew-resize",
  East: "ew-resize",
  NorthWest: "nwse-resize",
  NorthEast: "nesw-resize",
  SouthWest: "nesw-resize",
  SouthEast: "nwse-resize",
};
/** A grip element's rectangle, from its inline style. */
const rectOf = (g: HTMLElement) => ({
  x: parseFloat(g.style.left),
  y: parseFloat(g.style.top),
  width: parseFloat(g.style.width),
  height: parseFloat(g.style.height),
});
const grip = (edge: string) => grips().find((g) => g.dataset.edge === edge)!;
/** The grip element drawn over the page point (x, y), as a press there would hit it. */
const gripElementAt = (x: number, y: number) =>
  grips().find((g) => {
    const r = rectOf(g);
    return x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;
  });

beforeEach(() => {
  shell.tauri = true;
  shell.maximized = false;
  shell.resizeHandlers.clear();
  shell.startResizeDragging.mockClear();
  shell.startDragging.mockClear();
  shell.tiled = { top: false, right: false, bottom: false, left: false };
  shell.tiledListeners.clear();
  shell.invoke.mockClear();
  Object.defineProperty(window, "innerWidth", { value: 1144, configurable: true, writable: true });
  Object.defineProperty(window, "innerHeight", { value: 808, configurable: true, writable: true });
  ui.menu = null;
});

afterEach(async () => {
  while (mounted.length) unmount(mounted.pop()!);
  document.body.innerHTML = "";
  // Leave the window module's margin state as a fresh start would.
  shell.tauri = true;
  await shellTiles({}).catch(() => undefined);
  await shellSays(false).catch(() => undefined);
  noteTiled({ top: false, right: false, bottom: false, left: false });
  noteMaximized(false);
  vi.restoreAllMocks();
});

function expectNotMaximised() {
  const all = grips();
  // Four sides, and two arms for each of the four corners.
  expect(all).toHaveLength(12);
  for (const g of all) {
    expect(g.hasAttribute("data-no-drag"), `${g.dataset.edge} grip is no-drag`).toBe(true);
    expect(g.style.cursor, `${g.dataset.edge} cursor`).toBe(CURSORS[g.dataset.edge!]);
  }
  expect(new Set(all.map((g) => g.dataset.edge))).toEqual(new Set(Object.keys(CURSORS)));
  const dead = q("[data-deadzone]");
  expect(dead, "the margin dead zone").toBeTruthy();
  expect(dead!.hasAttribute("data-no-drag")).toBe(true);
  expect(document.querySelectorAll("[data-deadzone]")).toHaveLength(1);
  const root = q(".zoomroot")!;
  expect([root.style.left, root.style.top]).toEqual(["6px", "6px"]);
  expect(clipOf(1144, 808)).toEqual({ x: 6, y: 6, width: 1132, height: 796 });
  expect(q("#inside")!.closest(".zoomroot")).toBe(root);
  expect(root.closest("[data-mixer-layer]")).toBeTruthy();
  // Neither the dead zone nor a grip is inside the mixer layer (its clip would hide them).
  expect(dead!.closest("[data-mixer-layer]")).toBeNull();
  for (const g of all) expect(g.closest("[data-mixer-layer]")).toBeNull();
}
function expectMaximised() {
  expect(grips(), "no grip while maximised").toHaveLength(0);
  expect(q("[data-deadzone]"), "no dead zone while maximised").toBeNull();
  const root = q(".zoomroot")!;
  expect([root.style.left, root.style.top]).toEqual(["0px", "0px"]);
  expect(clipOf(1144, 808)).toEqual({ x: 0, y: 0, width: 1144, height: 808 });
}

describe("P-13 the frame follows the window", () => {
  it("draws the margin, the grips and the layer while not maximised, and reports the mixer's far edges", async () => {
    render();
    await settle();
    expectNotMaximised();
    expect(await logicalWindowSize()).toEqual({ width: 1138, height: 802 });
  });

  it("resizes from a left press on a grip only", async () => {
    render();
    await settle();
    const north = grips().find((g) => g.dataset.edge === "North")!;
    press(north, "mousedown", { button: 0 });
    expect(shell.startResizeDragging).toHaveBeenCalledTimes(1);
    expect(shell.startResizeDragging).toHaveBeenCalledWith("North");
    press(north, "mousedown", { button: 2 });
    expect(shell.startResizeDragging).toHaveBeenCalledTimes(1);
    expect(shell.startDragging).not.toHaveBeenCalled();
  });

  it("draws the grips where the geometry puts them: the corners and the middle of each side", async () => {
    render();
    await settle();
    const want = gripRects(1144, 808);
    for (const g of want) {
      const drawn = grips().filter((el) => el.dataset.edge === g.edge).map(rectOf);
      expect(drawn, g.edge).toEqual(g.rects);
    }
    expect(rectOf(grip("North"))).toEqual({ x: 500, y: 0, width: 144, height: 6 });
    expect(rectOf(grip("South"))).toEqual({ x: 500, y: 802, width: 144, height: 6 });
    expect(rectOf(grip("West"))).toEqual({ x: 0, y: 332, width: 6, height: 144 });
    expect(rectOf(grip("East"))).toEqual({ x: 1138, y: 332, width: 6, height: 144 });
    // A left press on the grip drawn over a point resizes from that grip.
    for (const [x, y, edge] of [[572, 1, "North"], [1, 404, "West"], [1141, 404, "East"], [572, 805, "South"], [20, 1, "NorthWest"], [1141, 790, "SouthEast"]] as const) {
      press(gripElementAt(x, y)!, "mousedown", { button: 0, clientX: x, clientY: y });
      expect(shell.startResizeDragging, `(${x}, ${y})`).toHaveBeenLastCalledWith(edge);
    }
    expect(shell.startResizeDragging).toHaveBeenCalledTimes(6);
    // Between a corner and the middle of a side no grip is drawn.
    for (const [x, y] of [[300, 1], [1, 300], [45, 1], [1, 45], [700, 805], [1141, 600]] as const) {
      expect(gripElementAt(x, y), `(${x}, ${y})`).toBeUndefined();
      expect(gripAt(want, x, y), `(${x}, ${y})`).toBeNull();
    }
  });

  it("keeps every press on a grip in the margin: no move, no menu, the default cancelled, the mixer sees nothing", async () => {
    render();
    await settle();
    const seen: string[] = [];
    const inside = q("#inside")!;
    for (const t of ["pointerdown", "mousedown", "mouseup", "click", "contextmenu"]) inside.addEventListener(t, () => seen.push(t));
    for (const g of grips()) {
      expect(press(g, "mousedown", { button: 2 }).defaultPrevented, `right press on ${g.dataset.edge}`).toBe(true);
      expect(press(g, "mousedown", { button: 1 }).defaultPrevented, `middle press on ${g.dataset.edge}`).toBe(true);
      expect(press(g, "contextmenu", { button: 2 }).defaultPrevented, "the engine's own menu").toBe(true);
    }
    expect(shell.startResizeDragging).not.toHaveBeenCalled();
    // A left press is the grip's own too: its default is cancelled and only the resize is asked for.
    expect(press(grip("West"), "mousedown", { button: 0, clientX: 1, clientY: 404 }).defaultPrevented).toBe(true);
    expect(shell.startResizeDragging).toHaveBeenCalledTimes(1);
    expect(shell.startResizeDragging).toHaveBeenCalledWith("West");
    expect(shell.startDragging).not.toHaveBeenCalled();
    expect(ui.menu).toBeNull();
    expect(seen).toEqual([]);
  });

  it("makes the dead zone swallow presses: nothing resizes or moves, no menu opens, the default is cancelled, the mixer sees nothing", async () => {
    render();
    await settle();
    // (300, 1) and (1, 100) are in the margin and in no grip: the geometry says so ...
    const area = mixerArea(1144, 808, false);
    for (const [x, y] of [[300, 1], [1, 100]] as const) {
      expect(gripAt(gripRects(1144, 808), x, y)).toBeNull();
      expect(x < area.x || x >= area.x + area.width || y < area.y || y >= area.y + area.height).toBe(true);
    }
    // ... and a press there does nothing.
    const seen: string[] = [];
    const inside = q("#inside")!;
    for (const t of ["pointerdown", "mousedown", "mouseup", "click", "contextmenu"]) inside.addEventListener(t, () => seen.push(t));
    const dead = q("[data-deadzone]")!;
    for (const [x, y] of [[300, 1], [1, 100]] as const) {
      for (const button of [0, 2]) {
        expect(press(dead, "pointerdown", { button, clientX: x, clientY: y }).defaultPrevented, `pointerdown ${button}`).toBe(true);
        expect(press(dead, "mousedown", { button, clientX: x, clientY: y }).defaultPrevented, `mousedown ${button}`).toBe(true);
      }
      expect(press(dead, "contextmenu", { button: 2, clientX: x, clientY: y }).defaultPrevented, "the engine's own menu").toBe(true);
    }
    expect(shell.startResizeDragging).not.toHaveBeenCalled();
    expect(shell.startDragging).not.toHaveBeenCalled();
    expect(ui.menu).toBeNull();
    expect(seen).toEqual([]);
  });

  it("lets an open menu see the press (it closes on any press outside it)", async () => {
    render();
    await settle();
    const onWindow = vi.fn();
    window.addEventListener("pointerdown", onWindow, true);
    press(q("[data-deadzone]")!, "pointerdown");
    press(grip("South"), "pointerdown");
    window.removeEventListener("pointerdown", onWindow, true);
    expect(onWindow).toHaveBeenCalledTimes(2);
  });

  it("drops the margin while maximised, and fires one resize event after each change once it is applied", async () => {
    render();
    await settle();
    // What the page looked like at the moment each resize event fired.
    const events: Array<{ left: string; grips: number }> = [];
    const record = () => {
      events.push({ left: q(".zoomroot")!.style.left, grips: grips().length });
    };
    window.addEventListener("resize", record);

    await shellSays(true);
    expectMaximised();
    expect(await logicalWindowSize()).toEqual({ width: 1144, height: 808 });
    expect(events).toEqual([{ left: "0px", grips: 0 }]);

    // The watcher is told again with no change (any resize while maximised): no new event.
    await shellSays(true);
    expect(events).toHaveLength(1);

    await shellSays(false);
    expectNotMaximised();
    expect(await logicalWindowSize()).toEqual({ width: 1138, height: 802 });
    expect(events).toEqual([
      { left: "0px", grips: 0 },
      { left: "6px", grips: 12 },
    ]);
    window.removeEventListener("resize", record);
  });

  it("has no margin, no grips and no dead zone outside the desktop shell", async () => {
    shell.tauri = false;
    render();
    await settle();
    expect(grips()).toHaveLength(0);
    expect(q("[data-deadzone]")).toBeNull();
    const root = q(".zoomroot")!;
    expect([root.style.left, root.style.top]).toEqual(["0px", "0px"]);
    expect(clipOf(1144, 808)).toEqual({ x: 0, y: 0, width: 1144, height: 808 });
    expect(await logicalWindowSize()).toEqual({ width: 1144, height: 808 });
    // The tiled watcher never asks or calls back outside the shell.
    await shellTiles({ left: true });
    expect(shell.invoke).not.toHaveBeenCalledWith("get_window_tiled");
    expect(grips()).toHaveLength(0);
    expect(clipOf(1144, 808)).toEqual({ x: 0, y: 0, width: 1144, height: 808 });
  });
});

describe("P-13 tiled edges have no margin and no grips (owner decision, 2026-11-10)", () => {
  const edges = () => new Set(grips().map((g) => g.dataset.edge));
  const rootAt = () => {
    const r = q(".zoomroot")!;
    return [r.style.left, r.style.top];
  };

  it("asks the shell once at start and keeps 6 px on every edge before any edge is tiled", async () => {
    render();
    await settle();
    expect(shell.invoke.mock.calls.filter(([c]) => c === "get_window_tiled")).toHaveLength(1);
    expectNotMaximised();
  });

  it("follows each tiling report, with one resize event per change of the margins", async () => {
    render();
    await settle();
    let resizes = 0;
    const count = () => void resizes++;
    window.addEventListener("resize", count);

    await shellTiles({ left: true });
    expect(edges()).toEqual(new Set(["North", "South", "East", "NorthEast", "SouthEast"]));
    expect(rootAt()).toEqual(["0px", "6px"]);
    expect(clipOf(1144, 808)).toEqual({ x: 0, y: 6, width: 1138, height: 796 });
    expect(await logicalWindowSize()).toEqual({ width: 1138, height: 802 });
    expect(resizes).toBe(1);
    // The grips that remain keep their rectangles, measured from the window's edges.
    expect(rectOf(grip("North"))).toEqual({ x: 500, y: 0, width: 144, height: 6 });
    expect(rectOf(grip("South"))).toEqual({ x: 500, y: 802, width: 144, height: 6 });
    expect(rectOf(grip("East"))).toEqual({ x: 1138, y: 332, width: 6, height: 144 });
    // The dead zone is still there on the top, right and bottom margins.
    const dead = q("[data-deadzone]")!;
    expect(dead).toBeTruthy();
    for (const [x, y] of [[1, 1], [300, 1]] as const) {
      expect(gripElementAt(x, y)).toBeUndefined();
      expect(gripAt(gripRects(1144, 808, shell.tiled), x, y)).toBeNull();
      expect(press(dead, "mousedown", { clientX: x, clientY: y }).defaultPrevented).toBe(true);
    }
    expect(shell.startResizeDragging).not.toHaveBeenCalled();

    await shellTiles({ top: true, left: true });
    expect(edges()).toEqual(new Set(["South", "East", "SouthEast"]));
    expect(rootAt()).toEqual(["0px", "0px"]);
    expect(clipOf(1144, 808)).toEqual({ x: 0, y: 0, width: 1138, height: 802 });
    expect(await logicalWindowSize()).toEqual({ width: 1138, height: 802 });
    expect(resizes).toBe(2);

    await shellTiles({ top: true, bottom: true, left: true });
    expect(edges()).toEqual(new Set(["East"]));
    expect(clipOf(1144, 808)).toEqual({ x: 0, y: 0, width: 1138, height: 808 });
    expect(await logicalWindowSize()).toEqual({ width: 1138, height: 808 });
    // The one grip left is where it always is.
    expect(rectOf(grip("East"))).toEqual({ x: 1138, y: 332, width: 6, height: 144 });
    expect(resizes).toBe(3);

    await shellTiles({ top: true, right: true, bottom: true, left: true });
    expect(grips()).toHaveLength(0);
    expect(q("[data-deadzone]")).toBeNull();
    expect(rootAt()).toEqual(["0px", "0px"]);
    expect(clipOf(1144, 808)).toEqual({ x: 0, y: 0, width: 1144, height: 808 });
    expect(await logicalWindowSize()).toEqual({ width: 1144, height: 808 });
    expect(resizes).toBe(4);

    // The same four again: nothing changes, no event.
    await shellTiles({ top: true, right: true, bottom: true, left: true });
    expect(resizes).toBe(4);

    await shellTiles({});
    expectNotMaximised();
    expect(await logicalWindowSize()).toEqual({ width: 1138, height: 802 });
    expect(resizes).toBe(5);
    window.removeEventListener("resize", count);
  });

  it("drops every margin while maximised whatever is tiled, and keeps the tiled edge flush on restore", async () => {
    render();
    await settle();
    await shellTiles({ left: true });
    await shellSays(true);
    expectMaximised();
    await shellSays(false);
    expect(edges().has("West")).toBe(false);
    expect(rootAt()).toEqual(["0px", "6px"]);
    expect(clipOf(1144, 808)).toEqual({ x: 0, y: 6, width: 1138, height: 796 });
  });

  it("uses the answer to the question when the window starts tiled", async () => {
    shell.tiled = { top: true, right: false, bottom: true, left: true };
    render();
    await settle();
    expect(edges()).toEqual(new Set(["East"]));
    expect(clipOf(1144, 808)).toEqual({ x: 0, y: 0, width: 1138, height: 808 });
  });
});
