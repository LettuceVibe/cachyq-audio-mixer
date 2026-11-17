// @vitest-environment jsdom
/** Chapter 90 P-23: the Colors panel's RESET and USE ALL reset every colour
 *  (chapter 50 §6.5; chapter 60 §7.8) whichever tab is open, in one change to
 *  the preferences. Nothing here reads a configuration directory: the
 *  preferences store talks to a spy. */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, unmount } from "svelte";
import { stubCanvas } from "../test/canvas";
import { appState, clone } from "../test/fixtures";
import { ipc } from "../lib/ipc";
import { mixer } from "../lib/state/mixer.svelte";
import { prefs } from "../lib/state/prefs.svelte";
import { applyTheme, stockPalette } from "../lib/state/theme";
import { ui } from "../lib/state/ui.svelte";
import { COLOR_FIELDS, lookOf, stockTheme } from "../lib/utils/looks";
import type { Theme, UiPrefs } from "../lib/types";
import ColorsPanel from "./ColorsPanel.svelte";

const mounted: Array<Record<string, unknown>> = [];
let saved: UiPrefs[] = [];

const click = (el: Element) => {
  el.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
  flushSync();
};
const must = <T,>(el: T | null | undefined, what: string): T => {
  expect(el, `${what} is on screen`).toBeTruthy();
  return el!;
};
const buttonByText = (root: ParentNode, text: string) =>
  must([...root.querySelectorAll("button")].find((b) => b.textContent?.trim() === text), `button ${text}`);
const swatches = (root: ParentNode) =>
  Object.fromEntries([...root.querySelectorAll(".sw")].map((b) => [b.querySelector(".swl")!.textContent!.trim(), b.querySelector(".swh")!.textContent!.trim()]));
const swatch = (root: ParentNode, label: string) =>
  must([...root.querySelectorAll<HTMLButtonElement>(".sw")].find((b) => b.querySelector(".swl")!.textContent!.trim() === label), `swatch ${label}`);
function pick(root: ParentNode, hex: string) {
  const input = must(root.querySelector<HTMLInputElement>('input[aria-label="Hex colour"]'), "hex field");
  input.value = hex;
  input.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}
/** Takes the writes since the last call (after the debounce has run). */
async function writes(): Promise<UiPrefs[]> {
  await vi.advanceTimersByTimeAsync(400);
  return saved.splice(0);
}
const chooseColumn = (root: ParentNode, name: string) => {
  click(buttonByText(root, "INDIVIDUAL SLIDERS ▾"));
  click(must([...document.querySelectorAll<HTMLElement>('[role="menuitemradio"]')].find((b) => b.textContent?.includes(name)), `${name} in the chooser`));
};
const chooseAll = (root: ParentNode, current: string) => {
  click(buttonByText(root, `${current} ▾`));
  click(must([...document.querySelectorAll<HTMLElement>('[role="menuitemradio"]')].find((b) => b.textContent?.includes("All sliders")), "All sliders"));
};

const RESET_TIP = "Reset all colors on every tab (buttons, knobs, meters and main app) to the defaults";
const USE_ALL_TIP = "Clear every color of this column and use the All sliders colors again";

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  const s = clone(appState());
  mixer.strips = s.strips;
  mixer.buses = s.buses;
  mixer.devices = s.devices;
  mixer.order = s.order!;
  mixer.connected = true;
  saved = [];
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  stubCanvas(); // LedPreview draws on the METERS tab
  vi.spyOn(ipc, "setUiPrefs").mockImplementation(async (p: UiPrefs) => {
    saved.push(clone(p));
    return p;
  });
  prefs.theme = stockTheme();
  applyTheme(prefs.theme);
  ui.colorsOpen = true;
});

afterEach(() => {
  while (mounted.length) unmount(mounted.pop()!);
  document.body.innerHTML = "";
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const TAB_LABEL = { buttons: "BUTTONS & KNOBS", meters: "METERS" } as const;
/** RESET and USE ALL ask first (owner request, 2026-11-12): the first click
 *  arms the plate ("ARE YOU SURE?") and changes nothing; the second acts. */
function confirmClick(root: ParentNode, plate: HTMLButtonElement) {
  click(plate);
  expect(plate.textContent?.trim(), "armed").toBe("ARE YOU SURE?");
  click(buttonByText(root, "ARE YOU SURE?"));
}

/** The case of P-23, starting with the panel on `startTab` (the old KNOBS
 *  tab reopens as BUTTONS & KNOBS). */
async function runCase(startTab: "buttons" | "knobs" | "meters") {
  ui.colorsNav = { tab: startTab, target: startTab === "buttons" ? "buttons" : startTab === "knobs" ? "ring" : "bottom", column: null };
  const shownTab = startTab === "meters" ? "meters" : "buttons";
  const root = document.createElement("div");
  document.body.append(root);
  mounted.push(mount(ColorsPanel, { target: root, props: {} }));
  flushSync();
  await writes(); // the panel's own remembering of the brushes

  // App-wide: BUTTONS, RING, POINTER, the RAINBOW palette, the BOTTOM brush.
  click(buttonByText(root, TAB_LABEL.buttons));
  click(swatch(root, "BUTTONS"));
  pick(root, "#FF0000");
  click(swatch(root, "KNOB RING"));
  pick(root, "#112233");
  click(swatch(root, "KNOB POINTER"));
  pick(root, "#445566");
  click(buttonByText(root, "METERS"));
  click(buttonByText(root, "RAINBOW"));
  click(swatch(root, "BOTTOM"));
  pick(root, "#123456");
  // Columns: in:Mic with its own EQ, ring and painted palette; in:Vox with its own A.
  prefs.setColor("in:Mic", "buttonEq", "#0000FF");
  prefs.setColor("in:Mic", "knobColor", "#AA0000");
  prefs.setLeds("in:Mic", Array.from({ length: 75 }, (_, i) => (i % 2 ? "#101010" : "#202020")));
  prefs.setColor("in:Vox", "buttonA", "#00FF00");
  const mic = JSON.parse(JSON.stringify(prefs.theme.columns["in:Mic"]));
  const vox = JSON.parse(JSON.stringify(prefs.theme.columns["in:Vox"]));
  await writes();
  // The one BUTTONS colour set every button field together.
  for (const f of ["buttonA", "buttonB", "buttonMute", "buttonSolo", "buttonDyn", "buttonEq", "buttonColor"] as const) {
    expect(prefs.theme[f], f).toBe("#FF0000");
  }
  expect(prefs.theme.ledColors).toHaveLength(75);

  // Back to the start tab, "All sliders" chosen.
  click(buttonByText(root, TAB_LABEL[shownTab]));
  const resetPlate = buttonByText(root, "RESET");
  expect(resetPlate.title).toBe(RESET_TIP);
  const swatchBefore = root.querySelector(".sw.sel .swl")!.textContent;

  // The first click only asks: nothing is written.
  click(resetPlate);
  expect(resetPlate.textContent?.trim()).toBe("ARE YOU SURE?");
  expect(await writes(), "no write on the first click").toHaveLength(0);
  expect(prefs.theme.buttonDyn).toBe("#FF0000");
  // The second click resets: one change, one write.
  click(buttonByText(root, "ARE YOU SURE?"));
  const w = await writes();
  expect(w, "one write after the 300 ms wait").toHaveLength(1);
  const t: Theme = w[0]!.theme;
  for (const f of COLOR_FIELDS) expect(t[f] ?? null, `saved ${f}`).toBeNull();
  expect(t.ledColors).toEqual([]);
  expect([t.meterBottom ?? "#00BA69", t.meterTop ?? "#8D00B8"]).toEqual(["#00BA69", "#8D00B8"]);
  const rootStyle = document.documentElement.style;
  for (const p of ["--btn-a", "--btn-b", "--btn-mute", "--btn-solo", "--btn-dyn", "--btn-eq", "--btn-color", "--knob-color", "--knob-pointer"]) {
    expect(rootStyle.getPropertyValue(p), `root ${p}`).toBe("");
  }
  expect(prefs.ledsFor(null)).toEqual(stockPalette());
  expect(stockPalette()).toHaveLength(75);
  // The columns keep exactly their own colours and their dots.
  expect(prefs.theme.columns["in:Mic"]).toEqual(mic);
  expect(prefs.theme.columns["in:Vox"]).toEqual(vox);
  expect(t.columns["in:Mic"]).toEqual(mic);
  // The tab and the selected swatch are unchanged; every swatch reads stock.
  expect(root.querySelector('[role="tab"][aria-selected="true"]')!.textContent!.trim()).toBe(TAB_LABEL[shownTab]);
  expect(root.querySelector(".sw.sel .swl")!.textContent).toBe(swatchBefore);
  click(buttonByText(root, TAB_LABEL.buttons));
  expect(swatches(root)).toEqual({ BUTTONS: "#00BA69", "KNOB RING": "#00BA69", "KNOB POINTER": "#B4B4B4" });
  click(buttonByText(root, "METERS"));
  expect(swatches(root)).toEqual({ BOTTOM: "#00BA69", TOP: "#8D00B8" });
  chooseColumn(root, "Mic");
  expect(buttonByText(root, "USE ALL").textContent).toBe("USE ALL");

  // A second RESET changes nothing (there is nothing to reset any more).
  chooseAll(root, "Mic");
  confirmClick(root, buttonByText(root, "RESET"));
  expect(JSON.parse(JSON.stringify(prefs.theme.columns))).toEqual({ "in:Mic": mic, "in:Vox": vox });

  // USE ALL on in:Mic, from whichever tab is open; it asks first too.
  click(buttonByText(root, TAB_LABEL[shownTab]));
  prefs.setColor(null, "buttonDyn", "#FF0000"); // an app-wide colour USE ALL must leave alone
  await writes();
  chooseColumn(root, "Mic");
  const useAll = buttonByText(root, "USE ALL");
  expect(useAll.title).toBe(USE_ALL_TIP);
  click(useAll);
  expect(prefs.theme.columns["in:Mic"], "the first click only asks").toEqual(mic);
  click(buttonByText(root, "ARE YOU SURE?"));
  const w2 = await writes();
  expect(w2, "one write").toHaveLength(1);
  expect(prefs.theme.columns["in:Mic"], "in:Mic's look is dropped").toBeUndefined();
  expect(prefs.theme.columns["in:Vox"]).toEqual(vox);
  expect(prefs.theme.buttonDyn, "the app-wide colours are untouched").toBe("#FF0000");
  expect(lookOf(prefs.theme, "in:Mic").knobColor).toBeNull();
  for (const tb of [TAB_LABEL.buttons, "METERS"]) {
    click(buttonByText(root, tb));
    for (const [l, v] of Object.entries(swatches(root))) {
      if (!["BOTTOM", "TOP"].includes(l)) expect(v, `${tb} ${l} follows All sliders`).toBe("ALL");
    }
  }
  // The dot has left the chooser; the other column's stays.
  click(buttonByText(root, "Mic ▾"));
  const items = [...document.querySelectorAll<HTMLElement>('[role="menuitemradio"]')];
  expect(items.find((b) => b.textContent?.includes("Mic"))?.querySelector(".dot"), "no dot on Mic").toBeNull();
  click(items[0]!);
  // A second USE ALL changes nothing.
  chooseColumn(root, "Mic");
  confirmClick(root, buttonByText(root, "USE ALL"));
  expect(prefs.theme.columns["in:Mic"]).toBeUndefined();
  expect(document.querySelector('[role="alertdialog"]'), "no dialog: the plate itself asks").toBeNull();
  // The tooltip of the RESET plate is still the all-tab text once "All sliders" is back.
  chooseAll(root, "Mic");
  expect(buttonByText(root, "RESET").title).toBe(RESET_TIP);
}

describe("P-23 RESET and USE ALL reset every colour", () => {
  for (const tab of ["knobs", "buttons", "meters"] as const) {
    it(`starting on the ${tab.toUpperCase()} tab`, async () => {
      await runCase(tab);
    });
  }
});
