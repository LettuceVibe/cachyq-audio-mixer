// @vitest-environment jsdom
/** Chapter 90 P-14 and P-15: the top bar's window chrome (chapter 50 §4.1,
 *  §5.13) against a fake window module. The fake records the shell requests
 *  (the page's own move request, the fallback, and the calls to
 *  `setMoveHandle`) and hands the test the maximise watcher's callback, so the
 *  test decides when the "shell" reports; `IS_TAURI` is switchable. The shell's
 *  handler never takes a press here (the flag is not set by the test): P-15 is
 *  the fallback. (P-13, the margin and the grips, is in frame.test.ts; P-12 in
 *  utils/grips.test.ts; the flag's logic, P-22, is in moveHandle.test.ts.)
 *
 *  DOM contract these tests rely on: the top bar is `.topbar`; the maximise
 *  button is the button labelled "Maximize" or "Restore". */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, unmount, type Component } from "svelte";
import TopBar from "./TopBar.svelte";

const fake = vi.hoisted(() => ({
  tauri: true,
  /** The watcher's callback while subscribed; the "shell" calls it. */
  report: null as ((maximized: boolean) => void) | null,
  startWindowDrag: vi.fn(),
  setMoveHandle: vi.fn(),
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
  // Like the real ones, they do nothing outside the shell.
  startWindowDrag: async () => void (fake.tauri && fake.startWindowDrag()),
  setMoveHandle: (over: boolean) => void (fake.tauri && fake.setMoveHandle(over)),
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
  fake.startWindowDrag.mockClear();
  fake.setMoveHandle.mockClear();
  fake.toggleMaximize.mockClear();
});

afterEach(() => {
  while (mounted.length) unmount(mounted.pop()!);
  document.body.innerHTML = "";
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

describe("P-15 the top bar's own move request (the fallback) and no double-click maximise", () => {
  const bareBar = async () => {
    const root = render(TopBar);
    await report(false);
    const bar = root.querySelector<HTMLElement>(".topbar")!;
    expect(bar).toBeTruthy();
    return bar;
  };
  const moves = (n: number) => {
    for (let i = 0; i < n; i++) window.dispatchEvent(new MouseEvent("pointermove", { buttons: 1 }));
  };

  it("(1) one request for a left press released before any movement", async () => {
    const bar = await bareBar();
    press(bar, "pointerdown", { detail: 1 });
    window.dispatchEvent(new MouseEvent("pointerup"));
    expect(fake.startWindowDrag).toHaveBeenCalledTimes(1);
  });

  it("(2) one request for the press of a double press and none for the dblclick", async () => {
    const bar = await bareBar();
    press(bar, "pointerdown", { detail: 1 });
    window.dispatchEvent(new MouseEvent("pointerup"));
    press(bar, "pointerdown", { detail: 2 });
    window.dispatchEvent(new MouseEvent("pointerup"));
    expect(fake.startWindowDrag).toHaveBeenCalledTimes(2);
    press(bar, "dblclick", { detail: 2 });
    expect(fake.startWindowDrag, "none for the dblclick").toHaveBeenCalledTimes(2);
    expect(fake.toggleMaximize, "no toggle-maximise request, ever").not.toHaveBeenCalled();
  });

  it("(3) three requests for a press held through four movements: the press and one at each of the first two movements", async () => {
    const bar = await bareBar();
    press(bar, "pointerdown");
    expect(fake.startWindowDrag).toHaveBeenCalledTimes(1);
    moves(1);
    expect(fake.startWindowDrag).toHaveBeenCalledTimes(2);
    moves(1);
    expect(fake.startWindowDrag).toHaveBeenCalledTimes(3);
    moves(2);
    expect(fake.startWindowDrag, "none at the third and fourth movements").toHaveBeenCalledTimes(3);
    window.dispatchEvent(new MouseEvent("pointerup"));
    moves(2);
    expect(fake.startWindowDrag, "none after the release").toHaveBeenCalledTimes(3);
    expect(fake.toggleMaximize).not.toHaveBeenCalled();
  });

  it("(3b) none at a movement after the release, even the first", async () => {
    const bar = await bareBar();
    press(bar, "pointerdown");
    window.dispatchEvent(new MouseEvent("pointerup"));
    moves(1);
    expect(fake.startWindowDrag).toHaveBeenCalledTimes(1);
  });

  it("(4) none for the profile chip, an element marked data-no-drag, or a right press", async () => {
    const bar = await bareBar();
    const chip = bar.querySelector(".profile button");
    expect(chip, "profile chip").toBeTruthy();
    press(chip!, "pointerdown", { detail: 1 });
    const noDrag = bar.querySelector("[data-no-drag]");
    expect(noDrag, "an element marked data-no-drag in the bar").toBeTruthy();
    press(noDrag!, "pointerdown", { detail: 1 });
    press(bar, "pointerdown", { button: 2 });
    moves(3);
    expect(fake.startWindowDrag).not.toHaveBeenCalled();
    expect(fake.toggleMaximize).not.toHaveBeenCalled();
  });

  it("(5) none outside the shell", async () => {
    fake.tauri = false;
    const root = render(TopBar);
    await settle();
    const bar = root.querySelector<HTMLElement>(".topbar")!;
    press(bar, "pointerdown");
    moves(3);
    expect(fake.startWindowDrag).toHaveBeenCalledTimes(0);
    expect(fake.setMoveHandle).not.toHaveBeenCalled();
  });
});
