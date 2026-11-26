// @vitest-environment jsdom
/** Chapter 90 P-01, P-02, P-07, P-09, P-10, P-11, P-16 and P-17: rules that
 *  live in the components (chapter 10; chapter 50 §3, §5). The components are
 *  mounted with the shared mixer store filled by hand and its commands spied
 *  on. (P-12 to P-15 are in utils/grips.test.ts and window.test.ts.)
 *
 *  DOM contract these tests rely on (B4 keeps it or updates the tests):
 *  - right-click menus go through `openMenu` (ui.menu), rendered by ContextMenu;
 *  - a strip's or bus's name row has class `name`; routing buttons are
 *    buttons whose text is the bus id;
 *  - knobs are `role="slider"` with the knob's caption as `aria-label`;
 *  - the device menu opens from its first button and lists `role="menuitem"`
 *    or `role="option"` entries;
 *  - the profile menu opens from its first button; each profile's pencil is a
 *    button labelled `Rename <name>`, and an invalid name field has
 *    `aria-invalid="true"`;
 *  - the device menu's trigger is a button with `aria-haspopup`, a direct
 *    child of the menu's outermost element; a full-layout header is
 *    `.header`, a Mini row's title line `.titleline`. */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, tick, unmount, type Component } from "svelte";
import type { BusId } from "../lib/types";
import { appState, bus, clone, defaultGate } from "../test/fixtures";
import { mixer } from "../lib/state/mixer.svelte";
import { ui, type MenuItem } from "../lib/state/ui.svelte";
import BusStrip from "./BusStrip.svelte";
import ContextMenu from "./ContextMenu.svelte";
import DeviceMenu from "./DeviceMenu.svelte";
import DynamicsPanel from "./DynamicsPanel.svelte";
import Fader from "./Fader.svelte";
import ColorsPanel from "./ColorsPanel.svelte";
import InputStrip from "./InputStrip.svelte";
import ProfileMenu from "./ProfileMenu.svelte";
import StripRack from "./StripRack.svelte";

const mounted: Array<Record<string, unknown>> = [];

function render<P extends Record<string, unknown>>(comp: Component<P>, props: P): HTMLElement {
  const target = document.createElement("div");
  document.body.append(target);
  mounted.push(mount(comp, { target, props }));
  flushSync();
  return target;
}

function fill() {
  const s = clone(appState());
  mixer.strips = s.strips;
  mixer.buses = s.buses;
  mixer.devices = s.devices;
  mixer.streams = s.streams ?? [];
  mixer.apps = s.apps ?? [];
  mixer.profileName = s.profileName;
  mixer.profiles = s.profiles ?? [];
  mixer.order = s.order!;
  mixer.connected = true;
}

const fire = (el: Element, type: string, init: MouseEventInit = {}) => {
  el.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, clientX: 20, clientY: 20, ...init }));
  flushSync();
};
const key = (el: EventTarget, k: string) => {
  el.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true }));
  flushSync();
};
const isSeparator = (i: MenuItem) => i.label.trim() === "" || /^[-—─]+$/.test(i.label.trim());
const labels = () => (ui.menu?.items ?? []).filter((i) => !isSeparator(i)).map((i) => i.label);
const buttons = (root: ParentNode) => [...root.querySelectorAll("button")];
/** An element the test needs: a missing one fails as an assertion. */
function must<T>(el: T | null | undefined, what: string): T {
  expect(el, `${what} is on screen`).toBeTruthy();
  return el!;
}

beforeEach(() => {
  fill();
  ui.menu = null;
  ui.dynStrip = null;
  ui.colorsOpen = false;
  // jsdom has no pointer capture.
  const proto = Element.prototype as unknown as Record<string, unknown>;
  proto.setPointerCapture ??= () => {};
  proto.releasePointerCapture ??= () => {};
  proto.hasPointerCapture ??= () => false;
});

afterEach(() => {
  while (mounted.length) unmount(mounted.pop()!);
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

describe("P-01 the bus-name menu", () => {
  function menuFor(ids: BusId[], id: BusId): string[] {
    mixer.buses = ids.map((b) => bus(b, b));
    const root = render(BusStrip, { bus: mixer.bus(id)! });
    fire(must(root.querySelector(".name"), "name row"), "contextmenu");
    return labels();
  }

  it("lists rename, minimise, the add items and remove for A3", () => {
    expect(menuFor(["A1", "A2", "B1", "B2", "A3"], "A3")).toEqual([
      "Rename…",
      "Minimize",
      "Add bus (B3)",
      "Add bus pair (A4 + B4)",
      "Remove A3",
    ]);
  });

  it("offers removing a complete pair", () => {
    expect(menuFor(["A1", "A2", "B1", "B2", "A3"], "A2")).toContain("Remove bus pair (A2 + B2)");
  });

  it("offers no new pair when eight are in use", () => {
    const all = [1, 2, 3, 4, 5, 6, 7, 8].flatMap((n) => [`A${n}`, `B${n}`] as BusId[]);
    const items = menuFor(all, "A1");
    expect(items.length).toBeGreaterThan(0);
    expect(items.some((l) => l.startsWith("Add bus pair"))).toBe(false);
  });

  it("offers no remove on the last bus", () => {
    const items = menuFor(["A1"], "A1");
    expect(items.length).toBeGreaterThan(0);
    expect(items.some((l) => l.startsWith("Remove"))).toBe(false);
  });
});

describe("P-02 remove asks for a second click", () => {
  async function check(open: () => void, op: "removeBus" | "removeBusPair") {
    const spy = vi.spyOn(mixer, op).mockResolvedValue();
    const menu = render(ContextMenu, {});
    open();
    const removeIndex = () => (ui.menu?.items ?? []).findIndex((i) => i.label.startsWith(op === "removeBus" ? "Remove A" : "Remove bus pair"));
    expect(removeIndex()).toBeGreaterThanOrEqual(0);
    const item = () => menu.querySelectorAll("button")[removeIndex()]!;

    fire(item(), "click");
    expect(item().textContent?.trim()).toBe("Click again to remove");
    expect(spy).not.toHaveBeenCalled();

    // Closing in between resets it.
    key(window, "Escape");
    open();
    expect(item().textContent?.trim()).not.toBe("Click again to remove");
    fire(item(), "click");
    fire(item(), "click");
    expect(spy).toHaveBeenCalledTimes(1);
  }

  it("in the bus-name menu", async () => {
    mixer.buses = (["A1", "A2", "B1", "B2"] as BusId[]).map((b) => bus(b, b));
    const root = render(BusStrip, { bus: mixer.bus("A2")! });
    await check(() => fire(root.querySelector(".name")!, "contextmenu"), "removeBus");
  });

  it("in the routing-button menu", async () => {
    mixer.buses = (["A1", "A2", "B1", "B2"] as BusId[]).map((b) => bus(b, b));
    const root = render(InputStrip, { strip: mixer.strip(3)! });
    const a2 = () => must(buttons(root).find((b) => b.textContent?.trim() === "A2"), "routing button A2");
    await check(() => fire(a2(), "contextmenu"), "removeBusPair");
  });
});

describe("P-07 the device menu", () => {
  const entries = (root: ParentNode) => [...root.querySelectorAll('[role="menuitem"], [role="option"]')];

  it("stays open after a pick and closes on outside press or Escape", () => {
    const spy = vi.spyOn(mixer, "setStripDevice").mockImplementation(() => {});
    const root = render(DeviceMenu, { target: { strip: 1 } });
    const opener = must(buttons(root)[0], "device menu button");
    fire(opener, "click");
    const list = entries(document.body);
    expect(list.length).toBeGreaterThan(1);
    expect(list[0]!.textContent?.trim()).toBe("None");

    fire(list[1]!, "click");
    expect(spy).toHaveBeenCalledTimes(1);
    expect(entries(document.body).length).toBeGreaterThan(1);

    fire(document.body, "pointerdown");
    fire(document.body, "click");
    expect(entries(document.body)).toHaveLength(0);

    fire(opener, "click");
    expect(entries(document.body).length).toBeGreaterThan(1);
    key(window, "Escape");
    expect(entries(document.body)).toHaveLength(0);
  });

  it("shows None selected for a strip on no device", () => {
    mixer.strip(1)!.hwKey = null;
    const root = render(DeviceMenu, { target: { strip: 1 } });
    expect(must(buttons(root)[0], "device menu button").textContent).toContain("None selected");
  });
});

describe("P-09 renaming a profile", () => {
  function typeInto(input: HTMLInputElement, text: string) {
    input.value = text;
    input.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
  }

  it("refuses a clashing name and keeps an unfinished one", () => {
    const spy = vi.spyOn(mixer, "renameProfile").mockResolvedValue();
    const root = render(ProfileMenu, {});
    const open = () => fire(must(buttons(root)[0], "profile menu button"), "click");
    open();
    fire(must(document.querySelector('button[aria-label="Rename Gaming"]'), "pencil for Gaming"), "click");
    const field = () => must(document.querySelector<HTMLInputElement>("input"), "name field");

    typeInto(field(), "podcast");
    expect(field().getAttribute("aria-invalid")).toBe("true");
    key(field(), "Enter");
    expect(spy).not.toHaveBeenCalled();

    typeInto(field(), "Stud");
    key(window, "Escape");
    expect(document.querySelector("input")).toBeNull();
    open();
    expect(field().value).toBe("Stud");
  });
});

describe("P-10 Escape during a knob turn", () => {
  /** A turn reads mouse events on the document only, never pointer events
   *  (chapter 50 §5.4). */
  function turn(slider: Element) {
    slider.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true, clientX: 50, clientY: 100, button: 0 }));
    for (const y of [95, 85, 70, 60]) document.dispatchEvent(new MouseEvent("mousemove", { bubbles: true, clientX: 50, clientY: y }));
    flushSync();
  }

  function trackDynamics() {
    vi.spyOn(mixer, "setGate").mockImplementation((id, g) => void (mixer.strip(id)!.gate = g));
    vi.spyOn(mixer, "setComp").mockImplementation((id, c) => void (mixer.strip(id)!.comp = c));
  }

  it("cancels the turn first, then closes the dynamics panel", () => {
    trackDynamics();
    ui.dynStrip = 1;
    const before = clone({ gate: mixer.strip(1)!.gate, comp: mixer.strip(1)!.comp });
    const root = render(DynamicsPanel, { strip: 1 });
    turn(must(root.querySelector('[role="slider"]'), "a dynamics knob"));
    expect(clone({ gate: mixer.strip(1)!.gate, comp: mixer.strip(1)!.comp }), "the turn changed something").not.toEqual(before);

    key(window, "Escape");
    expect(clone({ gate: mixer.strip(1)!.gate, comp: mixer.strip(1)!.comp })).toEqual(before);
    expect(ui.dynStrip).toBe(1);
    key(window, "Escape");
    expect(ui.dynStrip).toBeNull();
  });

  it("does the same with the Colours panel open", () => {
    trackDynamics();
    ui.colorsOpen = true;
    render(ColorsPanel, {});
    const before = clone(mixer.strip(1)!.gate);
    const root = render(InputStrip, { strip: mixer.strip(1)! });
    turn(must(root.querySelector('[role="slider"][aria-label="GATE"]'), "GATE knob"));
    expect(mixer.strip(1)!.gate, "the turn changed the gate").not.toEqual(before);

    key(window, "Escape");
    expect(clone(mixer.strip(1)!.gate)).toEqual(before);
    expect(ui.colorsOpen).toBe(true);
    key(window, "Escape");
    expect(ui.colorsOpen).toBe(false);
  });
});

describe("P-11 GATE knob: double-click versus Reset", () => {
  it("double-click switches the gate on; Reset does not", () => {
    const spy = vi.spyOn(mixer, "setGate").mockImplementation(() => {});
    mixer.strip(1)!.gate = { ...defaultGate(), thresholdDb: -30 };
    mixer.strip(3)!.gate = { ...defaultGate(), thresholdDb: -30 };

    const first = render(InputStrip, { strip: mixer.strip(1)! });
    fire(must(first.querySelector('[role="slider"][aria-label="GATE"]'), "GATE knob"), "dblclick");
    expect(spy).toHaveBeenLastCalledWith(1, expect.objectContaining({ thresholdDb: -40, enabled: true }));

    const second = render(InputStrip, { strip: mixer.strip(3)! });
    fire(must(second.querySelector('[role="slider"][aria-label="GATE"]'), "GATE knob"), "contextmenu");
    // The item reads "Reset to -40.0dB" (chapter 10 §5.6).
    const reset = (ui.menu?.items ?? []).find((i) => i.label.startsWith("Reset"));
    expect(reset).toBeDefined();
    reset!.action();
    expect(spy).toHaveBeenLastCalledWith(3, expect.objectContaining({ thresholdDb: -40, enabled: false }));
  });
});

describe("Knob press keeps the press's mouse events (build regression)", () => {
  /** Cancelling `pointerdown` makes the browser suppress the press's own
   *  mousemove and mouseup (Pointer Events: compatibility mouse events), which
   *  are all a turn listens to (chapter 50 §5.4). The knob cancels the mouse
   *  press instead, which stops text selection without suppressing anything. */
  it("does not cancel pointerdown, does cancel mousedown, and the turn ends on mouseup", () => {
    const spy = vi.spyOn(mixer, "setGate").mockImplementation(() => {});
    const root = render(InputStrip, { strip: mixer.strip(1)! });
    const knob = must(root.querySelector('[role="slider"][aria-label="GATE"]'), "GATE knob");

    const down = new MouseEvent("pointerdown", { bubbles: true, cancelable: true, clientX: 50, clientY: 100, button: 0 });
    knob.dispatchEvent(down);
    expect(down.defaultPrevented, "pointerdown must not be cancelled").toBe(false);
    const mdown = new MouseEvent("mousedown", { bubbles: true, cancelable: true, clientX: 50, clientY: 100, button: 0 });
    knob.dispatchEvent(mdown);
    expect(mdown.defaultPrevented, "mousedown is cancelled").toBe(true);

    document.dispatchEvent(new MouseEvent("mousemove", { bubbles: true, clientX: 50, clientY: 80 }));
    flushSync();
    expect(spy, "moving with the button held turns the knob").toHaveBeenCalled();

    document.dispatchEvent(new MouseEvent("mouseup", { bubbles: true, clientX: 50, clientY: 80, button: 0 }));
    flushSync();
    const calls = spy.mock.calls.length;
    document.dispatchEvent(new MouseEvent("mousemove", { bubbles: true, clientX: 50, clientY: 40 }));
    flushSync();
    expect(spy.mock.calls.length, "after release, movement no longer turns it").toBe(calls);
  });
});

describe("A press whose release never arrives does not stay armed", () => {
  /** The window can be hidden (or lose focus) while a button is held, and the
   *  mouseup or pointerup then never comes. The turn or drag must end at that
   *  point: otherwise the next move over the page carries it on from a stale
   *  position and changes a gain nobody pressed. */
  it("a knob turn ends when the window loses focus", () => {
    const spy = vi.spyOn(mixer, "setGate").mockImplementation(() => {});
    const root = render(InputStrip, { strip: mixer.strip(1)! });
    const knob = must(root.querySelector('[role="slider"][aria-label="GATE"]'), "GATE knob");
    knob.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true, clientX: 50, clientY: 100, button: 0 }));
    document.dispatchEvent(new MouseEvent("mousemove", { bubbles: true, clientX: 50, clientY: 90 }));
    flushSync();
    expect(spy, "the turn works while the window has focus").toHaveBeenCalled();
    window.dispatchEvent(new Event("blur"));
    flushSync();
    const calls = spy.mock.calls.length;
    document.dispatchEvent(new MouseEvent("mousemove", { bubbles: true, clientX: 50, clientY: 20 }));
    flushSync();
    expect(spy.mock.calls.length, "after the focus loss, movement does not turn it").toBe(calls);
  });

  it("a fader drag ends when the window loses focus", () => {
    const changes: number[] = [];
    const commits: number[] = [];
    const root = render(Fader, { value: 0, onchange: (db: number) => changes.push(db), oncommit: () => commits.push(1) });
    const fader = must(root.querySelector('[role="slider"]'), "fader");
    fader.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true, clientX: 10, clientY: 100, button: 0 }));
    fader.dispatchEvent(new MouseEvent("pointermove", { bubbles: true, clientX: 10, clientY: 90 }));
    flushSync();
    const moved = changes.length;
    expect(moved, "the press and the move changed the gain").toBeGreaterThan(1);
    window.dispatchEvent(new Event("blur"));
    flushSync();
    expect(commits.length, "the drag was committed once").toBe(1);
    fader.dispatchEvent(new MouseEvent("pointermove", { bubbles: true, clientX: 10, clientY: 10 }));
    flushSync();
    expect(changes.length, "after the focus loss, movement does not change it").toBe(moved);
  });
});

// ---- picking columns up (chapter 50 §3.4, §3.7, §5.12) ---------------------------

type Box = { left?: number; top: number; width?: number; height: number };

/** jsdom has no layout: give the elements the helper measures their rectangles. */
function stubRects(rects: Map<Element, Box>) {
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    const r = rects.get(this);
    const left = r?.left ?? 0;
    const top = r?.top ?? 0;
    const width = r?.width ?? 0;
    const height = r?.height ?? 0;
    return { left, top, width, height, x: left, y: top, right: left + width, bottom: top + height, toJSON: () => ({}) } as DOMRect;
  });
}
const pointer = (el: EventTarget, type: string, x: number, y: number) => {
  el.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, clientX: x, clientY: y }));
  flushSync();
};
/** Hovers at (x, y) on `target`: does its column get the grab cursor? */
function grabbableAt(col: HTMLElement, target: Element, x: number, y: number): boolean {
  col.parentElement!.dispatchEvent(new MouseEvent("pointerleave"));
  pointer(target, "pointermove", x, y);
  return col.classList.contains("grabbable");
}
/** Presses on `target` at (x, y) and moves 6 px (down, or right): is the column lifted? */
async function liftedBy(col: HTMLElement, target: Element, x: number, y: number, down: boolean): Promise<{ lifted: boolean; transform: string }> {
  const [tx, ty] = down ? [x, y + 6] : [x + 6, y];
  pointer(target, "pointerdown", x, y);
  pointer(window, "pointermove", tx, ty);
  const result = { lifted: col.classList.contains("reorder-lifted"), transform: col.style.transform };
  pointer(window, "pointerup", tx, ty);
  // Let a drop settle before the next press.
  await vi.advanceTimersByTimeAsync(400);
  return result;
}
const columns = () => [...document.querySelectorAll<HTMLElement>(".striprow > .strip")];
const columnNamed = (name: string) =>
  must(
    columns().find((c) => [...c.querySelectorAll(".name")].some((n) => n.textContent?.includes(name))),
    `column ${name}`,
  );

describe("P-16 full layout: a column is picked up only by its name line", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("starts a drag above the device menu only, for every kind of column", async () => {
    mixer.miniMode = false;
    mixer.order = { ...mixer.order, foldedStrips: [3] };
    render(StripRack, {});
    // An input column, a bus column and a mini virtual strip.
    const cols = [columnNamed("Mic"), columnNamed("Speakers"), columnNamed("Music")];
    // Card top 0, name row 8–26, device menu 31–53 (the fader zone, from 63, is not measured).
    const rects = new Map<Element, Box>();
    columns().forEach((c, i) => rects.set(c, { left: i * 130, top: 0, width: 118, height: 400 }));
    for (const col of cols) {
      const left = rects.get(col)!.left!;
      rects.set(must(col.querySelector(".name"), "name"), { left: left + 8, top: 8, width: 80, height: 18 });
      const faders = col.querySelectorAll("[data-faders]");
      expect(faders, "one data-faders element").toHaveLength(1);
      rects.set(faders[0]!, { left: left + 8, top: 31, width: 102, height: 22 });
    }
    stubRects(rects);

    for (const col of cols) {
      const left = rects.get(col)!.left!;
      const faders = col.querySelector<HTMLElement>("[data-faders]")!;
      const trigger = must(col.querySelector<HTMLButtonElement>("button[aria-haspopup]"), "device menu trigger");
      expect(trigger.parentElement, "data-faders is on the device menu's outermost element").toBe(faders);
      expect(faders.parentElement!.closest("[data-faders]"), "and on nothing around it").toBeNull();
      expect(col.querySelector("[data-grip]"), "no grip in the full layout").toBeNull();

      const name = col.querySelector(".name")!;
      const header = must(col.querySelector(".header"), "header");
      // The name, and the bare surface between the name row and the menu.
      expect(grabbableAt(col, name, left + 20, 15)).toBe(true);
      expect((await liftedBy(col, name, left + 20, 15, false)).lifted).toBe(true);
      expect(grabbableAt(col, header, left + 60, 28)).toBe(true);
      expect((await liftedBy(col, header, left + 60, 28, false)).lifted).toBe(true);
      // Between the menu and the fader zone, and in the side padding beside the menu.
      expect(grabbableAt(col, col, left + 60, 58)).toBe(false);
      expect((await liftedBy(col, col, left + 60, 58, false)).lifted).toBe(false);
      expect(grabbableAt(col, col, left + 4, 40)).toBe(false);
      expect((await liftedBy(col, col, left + 4, 40, false)).lifted).toBe(false);
      // The trigger opens the menu and drags nothing.
      expect((await liftedBy(col, trigger, left + 40, 40, false)).lifted).toBe(false);
      fire(trigger, "click");
      expect(col.querySelector('[role="listbox"]'), "the device menu opens").not.toBeNull();
      key(window, "Escape");
    }

    const folded = must(document.querySelector<HTMLElement>(".striprow > .strip.folded"), "minimised column");
    rects.set(folded, { left: 900, top: 0, width: 24, height: 400 });
    expect((await liftedBy(folded, folded, 910, 300, false)).lifted).toBe(true);
  });
});

describe("P-17 Mini layout: a row is picked up only by its row tab", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  /** Rows laid out top to bottom, 100 px apart. Each is drawn as the first
   *  row of a group: the rack's 18 px padding, then the 12 px tab, then the
   *  row body. */
  function layOut(rows: HTMLElement[]): Map<Element, Box> {
    const rects = new Map<Element, Box>();
    rows.forEach((row, i) => {
      const top = i * 100;
      rects.set(row, { left: 0, top, width: 800, height: row.classList.contains("folded") ? 26 : 96 });
      const tab = row.querySelector("[data-grip]");
      if (tab) rects.set(tab, { left: 8, top: top + 18, width: 60, height: 16 });
      const body = row.querySelector("[data-faders]");
      if (body) rects.set(body, { left: 8, top: top + 38, width: 784, height: 54 });
    });
    stubRects(rects);
    return rects;
  }

  it("marks the tab, lifts the row by it only, and gives it the name's roles", async () => {
    const setLabel = vi.spyOn(mixer, "setLabel").mockImplementation(() => {});
    mixer.miniMode = true;
    mixer.order = { ...mixer.order, foldedStrips: [3] };
    render(StripRack, {});
    const virtual = must(document.querySelector('[data-group="virtual"] .striprow'), "virtual group");
    const buses = must(document.querySelector('[data-group="buses"] .striprow'), "buses group");
    const input = virtual.firstElementChild as HTMLElement;
    const bus = buses.firstElementChild as HTMLElement;
    const folded = must(virtual.querySelector<HTMLElement>(".strip.folded"), "minimised row");
    const rects = layOut([...virtual.children, ...buses.children] as HTMLElement[]);

    for (const [row, name, badge] of [
      [input, "Music", null],
      [bus, "Speakers", "A1"],
    ] as const) {
      const grips = row.querySelectorAll("[data-grip]");
      expect(grips, `${name}: one data-grip element`).toHaveLength(1);
      const tab = grips[0] as HTMLElement;
      expect(tab.classList.contains("name"), "the tab carries the class name").toBe(true);
      expect(row.querySelectorAll(".name"), "nothing else is the name").toHaveLength(1);
      const body = row.querySelectorAll("[data-faders]");
      expect(body, "one data-faders element").toHaveLength(1);
      expect(body[0]!.parentElement, "the row body").toBe(row);
      expect(body[0]!.contains(tab)).toBe(false);
      expect(tab.textContent).toContain(name);
      if (badge) expect(tab.textContent?.trim().startsWith(badge), "the badge comes first").toBe(true);
      const rest = row.cloneNode(true) as HTMLElement;
      rest.querySelector("[data-grip]")!.remove();
      expect(rest.textContent, "no other part holds the name").not.toContain(name);
      if (badge) expect(rest.textContent, "no other part holds the badge").not.toContain(badge);

      const top = rects.get(row)!.top;
      const titleline = must(row.querySelector(".titleline"), "title line");
      // The title line's bare surface, the space right of the tab, and the rack's padding above it.
      const misses: Array<[Element, number, number]> = [
        [titleline, 300, top + 40],
        [row, 200, top + 24],
        [row, 20, top + 8],
      ];
      for (const [target, x, y] of misses) {
        expect(grabbableAt(row, target, x, y), `no grab cursor at ${x}, ${y - top}`).toBe(false);
        expect((await liftedBy(row, target, x, y, true)).lifted, `no drag from ${x}, ${y - top}`).toBe(false);
      }
      // The tab.
      expect(grabbableAt(row, tab, 20, top + 24)).toBe(true);
      const byTab = await liftedBy(row, tab, 20, top + 24, true);
      expect(byTab.lifted).toBe(true);
      expect(byTab.transform).toMatch(/^translateY\(/);
    }

    // Double-click: the rename field opens inside the tab, text selected; Enter renames.
    const tab = input.querySelector<HTMLElement>("[data-grip]")!;
    fire(tab, "dblclick");
    await tick();
    await tick();
    flushSync();
    const field = must(tab.querySelector("input"), "rename field in the tab");
    expect(field.value).toBe("Music");
    expect(document.activeElement).toBe(field);
    expect([field.selectionStart, field.selectionEnd]).toEqual([0, 5]);
    expect(field.maxLength).toBe(32);
    field.value = "Vocals";
    field.dispatchEvent(new Event("input", { bubbles: true }));
    key(field, "Enter");
    expect(setLabel).toHaveBeenCalledWith({ strip: 2 }, "Vocals");
    expect(tab.querySelector("input")).toBeNull();

    // Right-click: the column's own menu, from the tab; the bare row gives the group's menu.
    fire(tab, "contextmenu", { clientX: 20, clientY: 24 });
    expect(labels().slice(0, 2)).toEqual(["Rename…", "Minimize"]);
    expect(ui.menu?.title).toBe("Music");
    expect([ui.menu?.x, ui.menu?.y], "opened where the tab was pressed").toEqual([20, 24]);
    ui.menu = null;
    fire(input, "contextmenu", { clientX: 200, clientY: 24 });
    expect(labels()).not.toContain("Rename…");

    // A minimised row is dragged from anywhere on it.
    const fTop = rects.get(folded)!.top;
    expect((await liftedBy(folded, folded, 400, fTop + 10, true)).lifted).toBe(true);

    // Groups are still dragged by their label (chapter 60 §7.6), though they hold grips.
    const group = must(document.querySelector<HTMLElement>('[data-group="virtual"]'), "virtual group");
    const label = must(group.querySelector(".grouplabel"), "group label");
    expect((await liftedBy(group, label, 20, 5, true)).lifted).toBe(true);
  });
});
