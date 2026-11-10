// @vitest-environment jsdom
/** Chapter 90 P-22: the page keeps the shell's "pointer is over the window-move
 *  handle" flag current (chapter 50 §5.13; chapter 60 §5.3), and the real
 *  `setMoveHandle` wrapper sends only changes (chapter 60 §5.3).
 *
 *  The top bar and the rack are mounted in the frame's mixer layer (the page's
 *  inner size 1144 × 808) against a fake window module that records *every*
 *  call to `setMoveHandle` (the component must not call it for a repeated
 *  value either), with `IS_TAURI` switchable and `document.hasFocus` faked.
 *
 *  DOM contract: the top bar is `.topbar`; the profile chip is the button in
 *  `.profile`, inside its pop-menu wrapper (`data-no-drag`); the settings
 *  button is labelled "Settings"; a margin grip carries `data-edge`; an open
 *  pop menu has role `menu`. */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, unmount } from "svelte";
import { ui } from "../lib/state/ui.svelte";
import { bringsOverlay, onBareBar } from "../lib/utils/moveHandle";
import Harness from "../test/MoveHandleHarness.svelte";

const fake = vi.hoisted(() => ({
  tauri: true,
  focused: true,
  calls: [] as boolean[],
}));

vi.mock("../lib/ipc", async (original) => ({
  ...(await original<typeof import("../lib/ipc")>()),
  get IS_TAURI() {
    return fake.tauri;
  },
}));

vi.mock("../lib/window", async (original) => ({
  ...(await original<typeof import("../lib/window")>()),
  setMoveHandle: (over: boolean) => void fake.calls.push(over),
  startWindowDrag: async () => undefined,
  // Like the real one outside the shell, it does not call back by itself.
  watchMaximized: async () => () => {},
  watchTiled: async () => () => {},
}));

const mounted: Array<Record<string, unknown>> = [];
const settle = async () => {
  for (let i = 0; i < 4; i++) await Promise.resolve();
  flushSync();
};
async function render() {
  mounted.push(mount(Harness, { target: document.body, props: {} }));
  flushSync();
  await settle();
}
const q = <T extends Element = HTMLElement>(sel: string) => document.querySelector<T>(sel)!;
const moveTo = (el: Element | Window) => {
  el.dispatchEvent(new MouseEvent("pointermove", { bubbles: true, cancelable: true }));
  flushSync();
};
let hidden = false;

beforeEach(() => {
  fake.tauri = true;
  fake.focused = true;
  fake.calls.length = 0;
  hidden = false;
  vi.spyOn(document, "hasFocus").mockImplementation(() => fake.focused);
  Object.defineProperty(document, "hidden", { configurable: true, get: () => hidden });
  Object.defineProperty(window, "innerWidth", { value: 1144, configurable: true, writable: true });
  Object.defineProperty(window, "innerHeight", { value: 808, configurable: true, writable: true });
  ui.menu = null;
  ui.colorsOpen = false;
  ui.eqStrip = null;
  ui.dynStrip = null;
  ui.colorStrip = null;
});

afterEach(() => {
  while (mounted.length) unmount(mounted.pop()!);
  document.body.innerHTML = "";
  delete (document as unknown as Record<string, unknown>).hidden;
  vi.restoreAllMocks();
});

describe("P-22 the move-handle flag follows the pointer", () => {
  it("is set from pointer movement ahead of the press and cleared by controls, leaving, blur, menus and hiding", async () => {
    await render();
    const bar = q(".topbar");
    const wordmark = q(".topbar .wordmark");
    const space = q(".topbar .profile");
    const chip = q(".topbar .profile button");
    expect(chip.closest("[data-no-drag]"), "the chip is inside a pop-menu wrapper").toBeTruthy();
    const noDrag = document.createElement("span");
    noDrag.setAttribute("data-no-drag", "");
    noDrag.textContent = "x";
    bar.append(noDrag);
    const grip = q("[data-edge]");
    const rack = q(".rack");
    const gear = q('.topbar button[aria-label="Settings"]');

    // (1) three movements over the bare surface: one value.
    moveTo(wordmark);
    moveTo(bar);
    moveTo(space);
    expect(fake.calls).toEqual([true]);
    // (2) onto the profile chip; (3) back on the bar.
    moveTo(chip);
    moveTo(bar);
    // (4) onto the data-no-drag element; (5) back.
    moveTo(noDrag);
    moveTo(bar);
    expect(fake.calls).toEqual([true, false, true, false, true]);
    // (6) the pointer leaves the document; (7) a movement onto the bare bar.
    document.documentElement.dispatchEvent(new Event("pointerleave"));
    moveTo(bar);
    expect(fake.calls).toEqual([true, false, true, false, true, false, true]);
    // (8) the window loses focus.
    fake.focused = false;
    window.dispatchEvent(new Event("blur"));
    expect(fake.calls.at(-1)).toBe(false);
    expect(fake.calls).toHaveLength(8);
    // (9) a movement while it has no focus sends nothing; after it regains focus, one movement sets the flag.
    moveTo(bar);
    expect(fake.calls).toHaveLength(8);
    fake.focused = true;
    window.dispatchEvent(new Event("focus"));
    expect(fake.calls, "regaining the focus alone sets nothing").toHaveLength(8);
    moveTo(bar);
    expect(fake.calls).toHaveLength(9);
    expect(fake.calls.at(-1)).toBe(true);
    // (10) the pointer rests on the bar and the settings menu opens by keyboard: cleared at once.
    gear.focus();
    gear.click();
    flushSync();
    await settle();
    expect(q('[role="menu"]'), "the settings menu is open").toBeTruthy();
    expect(fake.calls).toHaveLength(10);
    expect(fake.calls.at(-1)).toBe(false);
    // While it is open a movement over the bare bar stays false.
    moveTo(bar);
    expect(fake.calls).toHaveLength(10);
    gear.click();
    flushSync();
    await settle();
    expect(document.querySelector('[role="menu"]')).toBeNull();
    expect(fake.calls, "closing the menu leaves the flag cleared").toHaveLength(10);
    moveTo(bar);
    expect(fake.calls).toHaveLength(11);
    expect(fake.calls.at(-1)).toBe(true);
    // (11) into the rack, then onto the margin grip (already false: nothing).
    moveTo(rack);
    expect(fake.calls).toHaveLength(12);
    expect(fake.calls.at(-1)).toBe(false);
    moveTo(grip);
    expect(fake.calls).toHaveLength(12);
    // (12) onto the bare bar, then the page becomes hidden.
    moveTo(bar);
    expect(fake.calls.at(-1)).toBe(true);
    hidden = true;
    document.dispatchEvent(new Event("visibilitychange"));
    expect(fake.calls.at(-1)).toBe(false);

    expect(fake.calls).toEqual([true, false, true, false, true, false, true, false, true, false, true, false, true, false]);
    for (let i = 1; i < fake.calls.length; i++) expect(fake.calls[i], `no two consecutive values are equal (${i})`).not.toBe(fake.calls[i - 1]);
  });

  it("is cleared at once when a panel opens, and by a pointer-out that went nowhere", async () => {
    await render();
    const bar = q(".topbar");
    moveTo(bar);
    expect(fake.calls).toEqual([true]);
    ui.colorsOpen = true;
    flushSync();
    expect(fake.calls).toEqual([true, false]);
    ui.colorsOpen = false;
    flushSync();
    expect(fake.calls, "closing it sets nothing").toEqual([true, false]);
    moveTo(bar);
    bar.dispatchEvent(new MouseEvent("pointerout", { bubbles: true, relatedTarget: null }));
    expect(fake.calls).toEqual([true, false, true, false]);
    // A pointer-out to another element is not a leave.
    moveTo(bar);
    bar.dispatchEvent(new MouseEvent("pointerout", { bubbles: true, relatedTarget: q(".topbar .profile") }));
    expect(fake.calls).toHaveLength(5);
  });

  it("makes no call at all outside the shell", async () => {
    fake.tauri = false;
    await render();
    const bar = q(".topbar");
    moveTo(bar);
    moveTo(q(".topbar .profile button"));
    moveTo(bar);
    window.dispatchEvent(new Event("blur"));
    document.documentElement.dispatchEvent(new Event("pointerleave"));
    ui.colorsOpen = true;
    flushSync();
    expect(fake.calls).toEqual([]);
  });
});

describe("the bare bar (chapter 50 §5.13 (a) to (e))", () => {
  const bar = () => {
    const el = document.createElement("header");
    el.innerHTML = `<div id="w">w</div><button id="b"><svg id="i"></svg></button><a id="a" href="#">a</a>
      <div role="slider" id="s"><span id="si"></span></div><div contenteditable="true" id="ce"></div>
      <div contenteditable="false" id="cf"></div><div data-no-drag id="nd"><span id="ndi"></span></div>
      <input id="in"><div role="menuitem" id="mi"></div><div role="button" id="rb"></div>`;
    document.body.append(el);
    return el;
  };
  afterEach(() => (document.body.innerHTML = ""));

  it("is the bar's own surface, not a control or anything marked data-no-drag", () => {
    const b = bar();
    const at = (id: string) => b.querySelector(`#${id}`);
    expect(onBareBar(b, b)).toBe(true);
    expect(onBareBar(at("w"), b)).toBe(true);
    expect(onBareBar(at("cf"), b), "contenteditable=false is no control").toBe(true);
    for (const id of ["b", "i", "a", "s", "si", "ce", "nd", "ndi", "in", "mi", "rb"]) expect(onBareBar(at(id), b), id).toBe(false);
    expect(onBareBar(document.body, b), "outside the bar").toBe(false);
    expect(onBareBar(null, b)).toBe(false);
    expect(onBareBar(at("w"), null)).toBe(false);
  });

  it("recognises a pop menu or dialog that was just added", () => {
    const menu = document.createElement("div");
    menu.setAttribute("role", "menu");
    const wrap = document.createElement("div");
    wrap.innerHTML = '<div><div role="dialog"></div></div>';
    expect(bringsOverlay(menu)).toBe(true);
    expect(bringsOverlay(wrap)).toBe(true);
    expect(bringsOverlay(document.createElement("div"))).toBe(false);
    expect(bringsOverlay(document.createTextNode("x"))).toBe(false);
  });
});

describe("P-22 the real setMoveHandle wrapper sends only changes", () => {
  it("sends over true and then false for false, true, true, false, false", async () => {
    vi.resetModules();
    const invoke = vi.fn(async () => undefined);
    vi.doMock("@tauri-apps/api/core", () => ({ invoke }));
    vi.doMock("../lib/ipc", () => ({ IS_TAURI: true }));
    const { setMoveHandle, MOVE_HANDLE_COMMAND } = await vi.importActual<typeof import("../lib/window")>("../lib/window");
    for (const v of [false, true, true, false, false]) setMoveHandle(v);
    expect(invoke.mock.calls).toEqual([
      [MOVE_HANDLE_COMMAND, { over: true }],
      [MOVE_HANDLE_COMMAND, { over: false }],
    ]);
    expect(MOVE_HANDLE_COMMAND).toBe("set_window_move_handle");
  });

  it("ignores a failing command, and does nothing outside the shell", async () => {
    vi.resetModules();
    const invoke = vi.fn(async () => {
      throw new Error("no such command");
    });
    vi.doMock("@tauri-apps/api/core", () => ({ invoke }));
    vi.doMock("../lib/ipc", () => ({ IS_TAURI: true }));
    const win = await vi.importActual<typeof import("../lib/window")>("../lib/window");
    expect(() => win.setMoveHandle(true)).not.toThrow();
    await Promise.resolve();
    expect(invoke).toHaveBeenCalledTimes(1);

    vi.resetModules();
    const none = vi.fn();
    vi.doMock("@tauri-apps/api/core", () => ({ invoke: none }));
    vi.doMock("../lib/ipc", () => ({ IS_TAURI: false }));
    const out = await vi.importActual<typeof import("../lib/window")>("../lib/window");
    out.setMoveHandle(true);
    out.setMoveHandle(false);
    expect(none).not.toHaveBeenCalled();
  });
});
