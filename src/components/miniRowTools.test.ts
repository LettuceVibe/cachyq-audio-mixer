// @vitest-environment jsdom
/** Chapter 90 P-17, the Mini row tools (owner request, 2026-11-10; chapter 50
 *  §3.4, §4.2): the reset and minimise buttons sit on the row tab, right after
 *  the name; pressing them starts no drag, rename or menu. (The tab's marking,
 *  the drag by the tab and the rename are in components.test.ts.)
 *
 *  jsdom does not lay out or apply the components' own style blocks, so the
 *  sizes are read from the components' source text and from `app.css`, as
 *  colours.test.ts does; the structure and behaviour are exercised for real. */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, tick, unmount } from "svelte";
import { appState, clone } from "../test/fixtures";
import { mixer } from "../lib/state/mixer.svelte";
import { ui } from "../lib/state/ui.svelte";
import headerSrc from "./ColumnHeader.svelte?raw";
import StripRack from "./StripRack.svelte";

const mounted: Array<Record<string, unknown>> = [];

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
function must<T>(el: T | null | undefined, what: string): T {
  expect(el, `${what} is on screen`).toBeTruthy();
  return el!;
}
const fire = (el: Element, type: string, init: MouseEventInit = {}) => {
  const ev = new MouseEvent(type, { bubbles: true, cancelable: true, clientX: 20, clientY: 20, ...init });
  el.dispatchEvent(ev);
  flushSync();
  return ev;
};
const pointer = (el: EventTarget, type: string, x: number, y: number) => {
  el.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, clientX: x, clientY: y }));
  flushSync();
};

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  fill();
  ui.menu = null;
  mixer.miniMode = true;
  const proto = Element.prototype as unknown as Record<string, unknown>;
  proto.setPointerCapture ??= () => {};
  proto.releasePointerCapture ??= () => {};
  proto.hasPointerCapture ??= () => false;
});

afterEach(() => {
  while (mounted.length) unmount(mounted.pop()!);
  document.body.innerHTML = "";
  vi.useRealTimers();
  vi.restoreAllMocks();
});

function renderRack() {
  const target = document.createElement("div");
  document.body.append(target);
  mounted.push(mount(StripRack, { target, props: {} }));
  flushSync();
}
const rowOf = (name: string) =>
  must(
    [...document.querySelectorAll<HTMLElement>(".striprow > .strip.row")].find((r) => r.querySelector("[data-grip]")?.textContent?.includes(name)),
    `row ${name}`,
  );
const tabOf = (row: HTMLElement) => must(row.querySelector<HTMLElement>("[data-grip]"), "row tab");
const toolsOf = (row: HTMLElement) => [...tabOf(row).querySelectorAll<HTMLButtonElement>("button")];
const resetOf = (row: HTMLElement) => must(toolsOf(row).find((b) => b.classList.contains("reset")), "reset tool");
const minimiseOf = (row: HTMLElement) => must(toolsOf(row).find((b) => b.classList.contains("minimise")), "minimise tool");

describe("P-17 the Mini row tools on the row tab", () => {
  it("puts reset and minimise on an input row's tab and minimise alone on a bus row's, after the name", () => {
    renderRack();
    const input = rowOf("Music");
    const tab = tabOf(input);
    const order = [...tab.children].map((c) => c.className.replace(/\s*svelte-\w+/g, "").trim() || c.tagName.toLowerCase());
    expect(order[0], "the name comes first").toContain("tablabel");
    expect(toolsOf(input).map((b) => b.textContent!.trim()), "reset (↺), then minimise").toEqual(["↺", ""]);
    expect(toolsOf(input).map((b) => b.classList.contains("reset") || b.classList.contains("minimise"))).toEqual([true, true]);
    expect(tab.querySelector(".tools")?.previousElementSibling?.classList.contains("tablabel"), "the tools follow the name").toBe(true);

    const bus = rowOf("Speakers");
    const busTab = tabOf(bus);
    expect(busTab.firstElementChild!.textContent!.trim(), "the badge first").toBe("A1");
    expect(toolsOf(bus), "a bus has the minimise button only").toHaveLength(1);
    expect(toolsOf(bus)[0]!.classList.contains("minimise")).toBe(true);
    expect(busTab.querySelector(".tools")?.previousElementSibling?.classList.contains("tablabel")).toBe(true);

    // The tools are controls in the tab: not grips, not the name.
    for (const row of [input, bus]) {
      for (const b of toolsOf(row)) {
        expect(b.hasAttribute("data-grip")).toBe(false);
        expect(b.classList.contains("name")).toBe(false);
        expect(b.closest(".name"), "inside the tab, which is the name").toBe(tabOf(row));
      }
      expect(row.querySelectorAll("[data-grip]")).toHaveLength(1);
      expect(row.querySelectorAll(".name")).toHaveLength(1);
      // The title line holds no reset and no minimise; its device menu is the header part.
      const line = must(row.querySelector(".titleline"), "title line");
      expect(line.querySelector(".reset, .minimise"), "no tools in the title line").toBeNull();
      expect(line.querySelector(".tools")).toBeNull();
      expect(line.querySelector(".header.inline > .device"), "the device menu fills the header part").toBeTruthy();
      expect(line.querySelector(".header.inline")!.children).toHaveLength(1);
    }
  });

  it("gives the tools the tooltips and accessible names of the full layout's tools", () => {
    renderRack();
    const row = rowOf("Music");
    expect(resetOf(row).title).toBe("Reset this strip");
    expect(minimiseOf(row).title).toBe("Minimize");
    expect(minimiseOf(row).getAttribute("aria-label")).toBe("Minimize Music");
    expect(minimiseOf(rowOf("Speakers")).getAttribute("aria-label")).toBe(`Minimize ${mixer.buses.find((b) => b.id === "A1")!.label}`);
    // The tools come before the device menu in keyboard order.
    const all = [...row.querySelectorAll<HTMLButtonElement>("button")];
    const trigger = must(row.querySelector<HTMLButtonElement>("button[aria-haspopup]"), "device menu trigger");
    expect(all.indexOf(resetOf(row))).toBeLessThan(all.indexOf(trigger));
    expect(all.indexOf(minimiseOf(row))).toBeLessThan(all.indexOf(trigger));
  });

  it("starts no drag, rename or menu from a press, a double-click or a right-click on a tool", async () => {
    renderRack();
    // Rects for the reorder helper: the tab and the body are measured.
    const rects = new Map<Element, { left: number; top: number; width: number; height: number }>();
    const rows = [rowOf("Music"), rowOf("Speakers")];
    rows.forEach((row, i) => {
      const top = i * 100;
      rects.set(row, { left: 0, top, width: 800, height: 96 });
      rects.set(tabOf(row), { left: 8, top: top + 18, width: 120, height: 16 });
      rects.set(must(row.querySelector("[data-faders]"), "row body"), { left: 8, top: top + 38, width: 784, height: 54 });
    });
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
      const r = rects.get(this) ?? { left: 0, top: 0, width: 0, height: 0 };
      return { ...r, x: r.left, y: r.top, right: r.left + r.width, bottom: r.top + r.height, toJSON: () => ({}) } as DOMRect;
    });
    const groupMenu = vi.fn();
    document.addEventListener("contextmenu", groupMenu);

    for (const row of rows) {
      const top = rects.get(row)!.top;
      const tab = tabOf(row);
      for (const tool of toolsOf(row)) {
        const y = top + 26;
        // Press and move 6 px: nothing is lifted, no grab cursor class.
        row.parentElement!.dispatchEvent(new MouseEvent("pointerleave"));
        pointer(tool, "pointermove", 100, y);
        expect(row.classList.contains("grabbable"), "no grab cursor over a tool").toBe(false);
        pointer(tool, "pointerdown", 100, y);
        pointer(window, "pointermove", 100, y + 6);
        expect(row.classList.contains("reorder-lifted"), "not lifted").toBe(false);
        pointer(window, "pointerup", 100, y + 6);
        expect(row.classList.contains("grabbable")).toBe(false);
        // Double-click: no rename field.
        fire(tool, "dblclick");
        await tick();
        expect(tab.querySelector("input"), "no rename field").toBeNull();
        // Right-click: no menu, the default is prevented and the event does not travel on.
        const ev = fire(tool, "contextmenu");
        expect(ev.defaultPrevented, "the default is prevented").toBe(true);
        expect(ui.menu, "no menu").toBeNull();
      }
    }
    expect(groupMenu, "the event stops at the tool: not even the group's menu gets it").not.toHaveBeenCalled();
    document.removeEventListener("contextmenu", groupMenu);
    // The rest of the tab still does its jobs.
    pointer(window, "pointerup", 0, 0);
    fire(tabOf(rows[0]!), "dblclick");
    await tick();
    expect(tabOf(rows[0]!).querySelector("input"), "the name still renames").toBeTruthy();
  });

  it("hides the tools while the name is renamed and brings them back with it", async () => {
    const setLabel = vi.spyOn(mixer, "setLabel").mockImplementation(() => {});
    renderRack();
    const row = rowOf("Music");
    const tab = tabOf(row);
    fire(tab, "dblclick");
    await tick();
    await tick();
    const field = must(tab.querySelector("input"), "rename field");
    expect(tab.querySelectorAll("button"), "the tools are hidden").toHaveLength(0);
    field.value = "Vocals";
    field.dispatchEvent(new Event("input", { bubbles: true }));
    field.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
    flushSync();
    expect(setLabel).toHaveBeenCalledWith({ strip: 2 }, "Vocals");
    expect(toolsOf(row), "the tools are back").toHaveLength(2);
  });

  it("asks twice to reset (SURE?), disarms after 2.5 s, and minimise folds the row", () => {
    const resetStrip = vi.spyOn(mixer, "resetStrip").mockResolvedValue(undefined);
    const setFolded = vi.spyOn(mixer, "setFolded").mockImplementation(() => {});
    renderRack();
    const row = rowOf("Music");
    const reset = resetOf(row);
    fire(reset, "click");
    expect(reset.textContent!.trim()).toBe("SURE?");
    expect(reset.classList.contains("armed"), "the on-plate look").toBe(true);
    expect(reset.title).toBe("Click again to reset this strip");
    expect(resetStrip).not.toHaveBeenCalled();
    vi.advanceTimersByTime(2000);
    fire(reset, "click");
    expect(resetStrip).toHaveBeenCalledTimes(1);
    expect(resetStrip).toHaveBeenCalledWith(2);
    expect(reset.textContent!.trim()).toBe("↺");

    // A press that is not followed up disarms after 2.5 s.
    fire(reset, "click");
    expect(reset.textContent!.trim()).toBe("SURE?");
    vi.advanceTimersByTime(3000);
    flushSync();
    expect(reset.textContent!.trim()).toBe("↺");
    expect(resetStrip).toHaveBeenCalledTimes(1);

    fire(minimiseOf(row), "click");
    expect(setFolded).toHaveBeenCalledWith({ strip: 2 }, true);
  });

  it("is drawn to the sizes of chapter 50 §3.4", () => {
    // The tokens of app.css (16, 180, 132 and 300 px) cannot be read here: vitest stubs `.css` files
    // to empty, so they are checked against the built stylesheet by hand (X-17 preparation).
    const rule = (sel: string) => headerSrc.match(new RegExp(`${sel.replace(/[.]/g, "\\.")}\\s*\\{([^}]*)\\}`))?.[1] ?? "";
    // The tab: 16 px tall, at most 180 px wide, tools 4 px after the name.
    expect(rule(".rowtab")).toContain("height: var(--row-name-tab-h);");
    expect(rule(".rowtab")).toContain("max-width: var(--row-tab-max-w);");
    expect(rule(".rowtab")).toContain("gap: 4px;");
    expect(rule(".rowtab")).toContain("padding: 0 6px;");
    expect(rule(".rowtab")).toContain("align-items: center;");
    // The rename field is 132 wide and as tall as the tab.
    expect(rule(".tabfield")).toContain("width: var(--row-head-w);");
    expect(rule(".tabfield")).toContain("height: var(--row-name-tab-h);");
    // The name gives way; the badge and the tools never shrink.
    expect(rule(".tablabel")).toMatch(/flex:\s*0 1 auto;/);
    expect(rule(".tablabel")).toContain("text-overflow: ellipsis;");
    expect(rule(".tabbadge")).toContain("flex: none;");
    expect(rule(".tools.onrow")).toContain("flex: none;");
    // The tools: 2 px apart, 13 px tall; reset at least 16 wide with 0 3px padding and 9 px mono; minimise 13 x 13.
    expect(rule(".tools.onrow")).toContain("gap: 2px;");
    expect(rule(".onrow .reset")).toContain("height: 13px;");
    expect(rule(".onrow .reset")).toContain("min-width: 16px;");
    expect(rule(".onrow .reset")).toContain("padding: 0 3px;");
    expect(rule(".onrow .reset")).toContain("font-size: 9px;");
    expect(rule(".onrow .minimise")).toContain("width: 13px;");
    expect(rule(".onrow .minimise")).toContain("height: 13px;");
    // The 7 px line of the minimise icon.
    expect(headerSrc).toContain('<path d="M1 4.5h7" />');
  });

  it("leaves the full layout as it was: tools at the right end of the name row, no tab, no grip", () => {
    mixer.miniMode = false;
    renderRack();
    expect(document.querySelectorAll("[data-grip]")).toHaveLength(0);
    expect(document.querySelectorAll(".rowtab")).toHaveLength(0);
    const cards = [...document.querySelectorAll<HTMLElement>(".striprow > .strip.card")];
    const input = must(cards.find((c) => c.querySelector(".name")?.textContent?.includes("Mic")), "input column");
    const tools = must(input.querySelector(".namerow .tools"), "tools in the name row");
    expect([...tools.querySelectorAll("button")].map((b) => b.className.replace(/\s*svelte-\w+/g, "").trim())).toEqual(["reset", "minimise"]);
    expect(tools.classList.contains("onrow")).toBe(false);
    const bus = must(cards.find((c) => c.querySelector(".name")?.textContent?.includes("Speakers")), "bus column");
    expect([...bus.querySelectorAll(".namerow .tools button")].map((b) => b.className.replace(/\s*svelte-\w+/g, "").trim())).toEqual(["minimise"]);
    // The full layout's sizes are still 16 px tall (and 16 x 16 for minimise), 3 px apart.
    const rule = (sel: string) => headerSrc.match(new RegExp(`\\n  ${sel.replace(/[.]/g, "\\.")}\\s*\\{([^}]*)\\}`))?.[1] ?? "";
    expect(rule(".reset")).toContain("height: 16px;");
    expect(rule(".minimise")).toContain("width: 16px;");
    expect(rule(".tools")).toContain("gap: 3px;");
  });
});
