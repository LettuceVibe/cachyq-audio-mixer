// @vitest-environment jsdom
/** Chapter 90 P-14 and P-15: the top bar's window chrome (chapter 50 §4.1,
 *  §5.13) against a fake window module. The fake records the shell requests
 *  and hands the test the maximise watcher's callback, so the test decides
 *  when the "shell" reports; `IS_TAURI` is switchable. (P-13, the margin and
 *  the grips, is in frame.test.ts; P-12 in utils/grips.test.ts.)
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
  fake.startWindowDrag.mockClear();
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

describe("P-15b a top-bar press that is not honoured is asked again", () => {
  it("re-sends the move request while the left button stays down and events keep coming, never after release", async () => {
    let now = 5000;
    vi.spyOn(performance, "now").mockImplementation(() => now);
    const root = render(TopBar);
    await report(false);
    const bar = root.querySelector<HTMLElement>(".topbar")!;

    press(bar, "pointerdown");
    expect(fake.startWindowDrag).toHaveBeenCalledTimes(1);
    now += 10;
    window.dispatchEvent(new MouseEvent("pointermove", { buttons: 1 }));
    expect(fake.startWindowDrag, "a quick move does not repeat the request").toHaveBeenCalledTimes(1);
    now += 100;
    window.dispatchEvent(new MouseEvent("pointermove", { buttons: 1 }));
    expect(fake.startWindowDrag).toHaveBeenCalledTimes(2);

    window.dispatchEvent(new MouseEvent("pointerup"));
    now += 500;
    window.dispatchEvent(new MouseEvent("pointermove", { buttons: 1 }));
    expect(fake.startWindowDrag, "no retry after the release").toHaveBeenCalledTimes(2);
    expect(fake.toggleMaximize).not.toHaveBeenCalled();
  });
});
