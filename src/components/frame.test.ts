// @vitest-environment jsdom
/** Chapter 90 P-13: the rebuilt root's frame and the rebuilt window module
 *  (chapter 50 §2, §5.13; chapter 60 §5.3), with the shell's window calls
 *  faked underneath (maximise state and its change events, the "get window
 *  tiled" answer and the window-tiled notice, start-resize, start-dragging).
 *  The page's inner size is 1144 × 808.
 *
 *  DOM contract: the mixer layer carries `data-mixer-layer` and its clip is an
 *  `inset(<T>px <R>px <B>px <L>px)`; the zoom root is `.zoomroot`; the margin dead zone carries
 *  `data-deadzone`; every grip carries `data-edge` (its `ResizeEdge`) and its
 *  cursor inline; the dead zone and every grip carry `data-no-drag`. */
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
  North: "s-resize",
  South: "n-resize",
  West: "e-resize",
  East: "w-resize",
  NorthWest: "se-resize",
  NorthEast: "sw-resize",
  SouthWest: "ne-resize",
  SouthEast: "nw-resize",
};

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
  expect([root.style.left, root.style.top]).toEqual(["4px", "4px"]);
  expect(clipOf(1144, 808)).toEqual({ x: 4, y: 4, width: 1136, height: 800 });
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
    expect(await logicalWindowSize()).toEqual({ width: 1140, height: 804 });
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

  it("makes the dead zone swallow presses: nothing resizes or moves, no menu opens, the default is cancelled, the mixer sees nothing", async () => {
    render();
    await settle();
    // (300, 2) is in the margin and in no grip: the geometry says so ...
    expect(gripAt(gripRects(1144, 808), 300, 2)).toBeNull();
    const area = mixerArea(1144, 808, false);
    expect(300 < area.x || 300 >= area.x + area.width || 2 < area.y || 2 >= area.y + area.height).toBe(true);
    // ... and a press there does nothing.
    const seen: string[] = [];
    const inside = q("#inside")!;
    for (const t of ["pointerdown", "mousedown", "mouseup", "click", "contextmenu"]) inside.addEventListener(t, () => seen.push(t));
    const dead = q("[data-deadzone]")!;
    for (const button of [0, 2]) {
      expect(press(dead, "pointerdown", { button, clientX: 300, clientY: 2 }).defaultPrevented, `pointerdown ${button}`).toBe(true);
      expect(press(dead, "mousedown", { button, clientX: 300, clientY: 2 }).defaultPrevented, `mousedown ${button}`).toBe(true);
    }
    expect(press(dead, "contextmenu", { button: 2, clientX: 300, clientY: 2 }).defaultPrevented, "the engine's own menu").toBe(true);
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
    window.removeEventListener("pointerdown", onWindow, true);
    expect(onWindow).toHaveBeenCalledTimes(1);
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
    expect(await logicalWindowSize()).toEqual({ width: 1140, height: 804 });
    expect(events).toEqual([
      { left: "0px", grips: 0 },
      { left: "4px", grips: 12 },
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

  it("asks the shell once at start and keeps 4 px on every edge before any edge is tiled", async () => {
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
    expect(rootAt()).toEqual(["0px", "4px"]);
    expect(clipOf(1144, 808)).toEqual({ x: 0, y: 4, width: 1140, height: 800 });
    expect(await logicalWindowSize()).toEqual({ width: 1140, height: 804 });
    expect(resizes).toBe(1);
    // The dead zone is still there on the top, right and bottom margins.
    const dead = q("[data-deadzone]")!;
    expect(dead).toBeTruthy();
    expect(gripAt(gripRects(1144, 808, shell.tiled), 300, 2)).toBeNull();
    expect(press(dead, "mousedown", { clientX: 300, clientY: 2 }).defaultPrevented).toBe(true);
    expect(shell.startResizeDragging).not.toHaveBeenCalled();

    await shellTiles({ top: true, left: true });
    expect(edges()).toEqual(new Set(["South", "East", "SouthEast"]));
    expect(rootAt()).toEqual(["0px", "0px"]);
    expect(clipOf(1144, 808)).toEqual({ x: 0, y: 0, width: 1140, height: 804 });
    expect(await logicalWindowSize()).toEqual({ width: 1140, height: 804 });
    expect(resizes).toBe(2);

    await shellTiles({ top: true, bottom: true, left: true });
    expect(edges()).toEqual(new Set(["East"]));
    expect(clipOf(1144, 808)).toEqual({ x: 0, y: 0, width: 1140, height: 808 });
    expect(await logicalWindowSize()).toEqual({ width: 1140, height: 808 });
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
    expect(await logicalWindowSize()).toEqual({ width: 1140, height: 804 });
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
    expect(rootAt()).toEqual(["0px", "4px"]);
    expect(clipOf(1144, 808)).toEqual({ x: 0, y: 4, width: 1140, height: 800 });
  });

  it("uses the answer to the question when the window starts tiled", async () => {
    shell.tiled = { top: true, right: false, bottom: true, left: true };
    render();
    await settle();
    expect(edges()).toEqual(new Set(["East"]));
    expect(clipOf(1144, 808)).toEqual({ x: 0, y: 0, width: 1140, height: 808 });
  });
});
