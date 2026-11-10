// @vitest-environment jsdom
/** Chapter 90 P-01, P-02, P-07, P-09, P-10 and P-11: rules that live in the
 *  components (chapter 10; chapter 50 §5). The components are mounted with
 *  the shared mixer store filled by hand and its commands spied on.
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
 *    `aria-invalid="true"`. */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, unmount, type Component } from "svelte";
import type { BusId } from "../lib/types";
import { appState, bus, clone, defaultGate } from "../test/fixtures";
import { mixer } from "../lib/state/mixer.svelte";
import { ui, type MenuItem } from "../lib/state/ui.svelte";
import BusStrip from "./BusStrip.svelte";
import ContextMenu from "./ContextMenu.svelte";
import DeviceMenu from "./DeviceMenu.svelte";
import DynamicsPanel from "./DynamicsPanel.svelte";
import ColorsPanel from "./ColorsPanel.svelte";
import InputStrip from "./InputStrip.svelte";
import ProfileMenu from "./ProfileMenu.svelte";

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

describe("P-12 a knob press leaves the mouse events of the press alone", () => {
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
