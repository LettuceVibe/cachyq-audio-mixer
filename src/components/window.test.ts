// @vitest-environment jsdom
/** Chapter 90 P-13, P-14 and P-15: the window chrome (chapter 50 §4.1,
 *  §5.13) against a fake window module. The fake records the shell requests
 *  and hands the test the maximise watcher's callback, so the test decides
 *  when the "shell" reports; `IS_TAURI` is switchable.
 *
 *  DOM contract these tests rely on: every grip is an element carrying
 *  `data-no-drag` and `data-edge` (its `ResizeEdge`), its cursor set inline;
 *  the top bar is `.topbar`; the maximise button is the button labelled
 *  "Maximize" or "Restore". */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, unmount, type Component } from "svelte";
import ResizeHandles from "./ResizeHandles.svelte";
import TopBar from "./TopBar.svelte";

const fake = vi.hoisted(() => ({
  tauri: true,
  /** The watcher's callback while subscribed; the "shell" calls it. */
  report: null as ((maximized: boolean) => void) | null,
  startResizeDragging: vi.fn(),
  startWindowDrag: vi.fn(),
  toggleMaximize: vi.fn(),
}));

vi.mock("../lib/ipc", async (original) => ({
  ...(await original<typeof import("../lib/ipc")>()),
  get IS_TAURI() {
    return fake.tauri;
  },
}));

vi.mock("../lib/window", async (original) => ({
  ...(await original<typeof import("../lib/window")>()),
  startResizeDragging: async (edge: string) => void fake.startResizeDragging(edge),
  startWindowDrag: async () => void fake.startWindowDrag(),
  toggleMaximize: async () => void fake.toggleMaximize(),
  // Like the real one outside the shell, it does not call back by itself.
  watchMaximized: async (cb: (maximized: boolean) => void) => {
    fake.report = cb;
    return () => {
      if (fake.report === cb) fake.report = null;
    };
  },
}));

const mounted: Array<Record<string, unknown>> = [];
function render(comp: Component<Record<string, never>>): HTMLElement {
  const target = document.createElement("div");
  document.body.append(target);
  mounted.push(mount(comp, { target, props: {} }));
  flushSync();
  return target;
}
/** Lets the watcher subscription (a promise) settle. */
const settle = async () => {
  await Promise.resolve();
  await Promise.resolve();
  flushSync();
};
async function report(maximized: boolean) {
  await settle();
  expect(fake.report, "the component watches the maximise state").toBeTruthy();
  fake.report!(maximized);
  flushSync();
}
const press = (el: Element, type: string, init: MouseEventInit = {}) => {
  el.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, ...init }));
  flushSync();
};

beforeEach(() => {
  fake.tauri = true;
  fake.report = null;
  fake.startResizeDragging.mockClear();
  fake.startWindowDrag.mockClear();
  fake.toggleMaximize.mockClear();
});

afterEach(() => {
  while (mounted.length) unmount(mounted.pop()!);
  document.body.innerHTML = "";
});

describe("P-13 the resize grips follow the window", () => {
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
  const grips = () => [...document.querySelectorAll<HTMLElement>("[data-edge]")];

  it("are drawn while not maximised, marked no-drag, with their cursors, and resize on a left press", async () => {
    render(ResizeHandles);
    await report(false);
    const all = grips();
    // Four sides, and two arms for each of the four corners.
    expect(all).toHaveLength(12);
    for (const g of all) {
      expect(g.hasAttribute("data-no-drag"), `${g.dataset.edge} grip is no-drag`).toBe(true);
      expect(g.style.cursor, `${g.dataset.edge} cursor`).toBe(CURSORS[g.dataset.edge!]);
    }
    expect(new Set(all.map((g) => g.dataset.edge))).toEqual(new Set(Object.keys(CURSORS)));

    const north = all.find((g) => g.dataset.edge === "North")!;
    press(north, "mousedown", { button: 0 });
    expect(fake.startResizeDragging).toHaveBeenCalledTimes(1);
    expect(fake.startResizeDragging).toHaveBeenCalledWith("North");
    press(north, "mousedown", { button: 2 });
    expect(fake.startResizeDragging).toHaveBeenCalledTimes(1);

    await report(true);
    expect(grips(), "no grip while maximised").toHaveLength(0);
    await report(false);
    expect(grips()).toHaveLength(12);
  });

  it("are never drawn outside the desktop shell", async () => {
    fake.tauri = false;
    render(ResizeHandles);
    await settle();
    expect(grips()).toHaveLength(0);
    fake.report?.(false);
    flushSync();
    expect(grips()).toHaveLength(0);
  });
});

describe("P-14 the maximise button shows the window's state", () => {
  const maxButton = () => {
    const b = document.querySelector<HTMLButtonElement>('.topbar button[aria-label="Maximize"], .topbar button[aria-label="Restore"]');
    expect(b, "maximise button").toBeTruthy();
    return b!;
  };
  function expectMaximize() {
    const b = maxButton();
    expect(b.title).toBe("Maximize");
    expect(b.getAttribute("aria-label")).toBe("Maximize");
    const rects = b.querySelectorAll("svg rect");
    expect(rects).toHaveLength(1);
    expect(b.querySelectorAll("svg path")).toHaveLength(0);
    // A 7 px square outline centred in the 12 px box.
    expect(Number(rects[0]!.getAttribute("width"))).toBe(7);
    expect(Number(rects[0]!.getAttribute("height"))).toBe(7);
  }
  function expectRestore() {
    const b = maxButton();
    expect(b.title).toBe("Restore");
    expect(b.getAttribute("aria-label")).toBe("Restore");
    const rects = b.querySelectorAll("svg rect");
    const paths = b.querySelectorAll("svg path");
    expect(rects).toHaveLength(1);
    expect(paths).toHaveLength(1);
    // Front square (2, 4)–(8, 10), drawn whole.
    const r = rects[0]!;
    const n = (a: string) => Number(r.getAttribute(a));
    expect([n("x"), n("y"), n("x") + n("width"), n("y") + n("height")]).toEqual([2, 4, 8, 10]);
    // Back square: the open path (4, 4) → (4, 2) → (10, 2) → (10, 8) → (8, 8).
    expect(paths[0]!.getAttribute("d")?.replace(/\s+/g, "")).toBe("M44V2h6v6H8");
  }

  it("reads Maximize, then Restore, and changes only when the watcher reports", async () => {
    render(TopBar);
    await report(false);
    expectMaximize();

    fake.report!(true);
    flushSync();
    expectRestore();

    press(maxButton(), "click");
    expect(fake.toggleMaximize).toHaveBeenCalledTimes(1);
    await settle();
    expectRestore();

    fake.report!(false);
    flushSync();
    expectMaximize();
  });

  it("stays Maximize when the watcher never reports (outside the shell)", async () => {
    fake.tauri = false;
    render(TopBar);
    await settle();
    expectMaximize();
  });
});

describe("P-15 the top bar has no double-click maximise", () => {
  it("starts a move on every bare press and never toggles maximise", async () => {
    const root = render(TopBar);
    await report(false);
    const bar = root.querySelector<HTMLElement>(".topbar")!;
    expect(bar).toBeTruthy();

    press(bar, "pointerdown", { detail: 1 });
    press(bar, "pointerdown", { detail: 2 });
    press(bar, "dblclick", { detail: 2 });
    expect(fake.startWindowDrag).toHaveBeenCalledTimes(2);
    expect(fake.toggleMaximize).not.toHaveBeenCalled();

    // The profile chip, and an element marked data-no-drag (a menu wrapper).
    const chip = bar.querySelector(".profile button");
    expect(chip, "profile chip").toBeTruthy();
    press(chip!, "pointerdown", { detail: 1 });
    const noDrag = bar.querySelector("[data-no-drag]");
    expect(noDrag, "an element marked data-no-drag in the bar").toBeTruthy();
    press(noDrag!, "pointerdown", { detail: 1 });
    expect(fake.startWindowDrag).toHaveBeenCalledTimes(2);
    expect(fake.toggleMaximize).not.toHaveBeenCalled();
  });
});
