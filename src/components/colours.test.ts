// @vitest-environment jsdom
/** Chapter 90 P-18, P-19 and P-20: the new stock look, the colours of DYN, EQ and
 *  COLOR, and M and S lighting like every other button (chapter 10 §9.5; chapter 30 §5.6; chapter 50 §1.1, §1.7, §6.5;
 *  chapter 60 §7.7).
 *
 *  jsdom does not lay out or apply the components' own style blocks, so what
 *  the stylesheet says is read from the components' source text (the `var()`
 *  fallbacks; vitest stubs `.css` files to empty, so the tokens of `app.css`
 *  are checked against the built stylesheet by hand); what the panel and the stores do
 *  is exercised for real. Nothing here reads a configuration directory: the
 *  preferences store talks to a spy, never to disk. */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, unmount } from "svelte";
import { appState, clone } from "../test/fixtures";
import { ipc } from "../lib/ipc";
import { mixer } from "../lib/state/mixer.svelte";
import { prefs } from "../lib/state/prefs.svelte";
import { applyTheme, ledColors, stockPalette } from "../lib/state/theme";
import { ui } from "../lib/state/ui.svelte";
import { LED_COUNT, classicPalette } from "../lib/utils/led";
import { BUTTON_FIELDS, COLOR_FIELDS, columnVars, lookOf, lookVars, stockTheme, withColor } from "../lib/utils/looks";
import type { Theme, UiPrefs } from "../lib/types";
import ColorsPanel from "./ColorsPanel.svelte";
import knobSrc from "./Knob.svelte?raw";
import inputStripSrc from "./InputStrip.svelte?raw";
import busStripSrc from "./BusStrip.svelte?raw";
import knobRowSrc from "./KnobRow.svelte?raw";
import colorsPanelSrc from "./ColorsPanel.svelte?raw";
import contextMenuSrc from "./ContextMenu.svelte?raw";
import topBarSrc from "./TopBar.svelte?raw";

const SOURCES: Record<string, string> = {
  "components/Knob.svelte": knobSrc,
  "components/InputStrip.svelte": inputStripSrc,
  "components/BusStrip.svelte": busStripSrc,
  "components/KnobRow.svelte": knobRowSrc,
  "components/ColorsPanel.svelte": colorsPanelSrc,
  "components/ContextMenu.svelte": contextMenuSrc,
  "components/TopBar.svelte": topBarSrc,
};
const src = (path: string): string => SOURCES[path] ?? "";

/** The 75 lights of chapter 40 §10.3, worked out from the formula there. */
function blend(): string[] {
  const from = [0x00, 0xba, 0x69];
  const to = [0x8d, 0x00, 0xb8];
  return Array.from({ length: LED_COUNT }, (_, i) => {
    const ch = from.map((c0, k) => Math.floor(c0 + ((to[k]! - c0) * i) / (LED_COUNT - 1) + 0.5));
    return "#" + ch.map((c) => c.toString(16).toUpperCase().padStart(2, "0")).join("");
  });
}

const mounted: Array<Record<string, unknown>> = [];
function renderPanel(): HTMLElement {
  const target = document.createElement("div");
  document.body.append(target);
  mounted.push(mount(ColorsPanel, { target, props: {} }));
  flushSync();
  return target;
}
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

/** The swatches in order: label and what they show. */
function swatches(root: ParentNode): Array<{ label: string; shows: string }> {
  return [...root.querySelectorAll(".sw")].map((b) => ({
    label: b.querySelector(".swl")!.textContent!.trim(),
    shows: b.querySelector(".swh")!.textContent!.trim(),
  }));
}
const swatch = (root: ParentNode, label: string) =>
  must([...root.querySelectorAll<HTMLButtonElement>(".sw")].find((b) => b.querySelector(".swl")!.textContent!.trim() === label), `swatch ${label}`);

function pick(root: ParentNode, hex: string) {
  const input = must(root.querySelector<HTMLInputElement>('input[aria-label="Hex colour"]'), "hex field");
  input.value = hex;
  input.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}

/** What the store last sent to the backend. */
let saved: UiPrefs[] = [];

beforeEach(() => {
  const s = clone(appState());
  mixer.strips = s.strips;
  mixer.buses = s.buses;
  mixer.devices = s.devices;
  mixer.order = s.order!;
  mixer.connected = true;
  saved = [];
  // jsdom has no ResizeObserver (the meter strip uses one).
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  vi.spyOn(ipc, "setUiPrefs").mockImplementation(async (p: UiPrefs) => {
    saved.push(clone(p));
    return p;
  });
  prefs.theme = stockTheme();
  applyTheme(prefs.theme);
  ui.colorsOpen = true;
  ui.colorsNav = { tab: "buttons", target: "a", column: null };
});

afterEach(() => {
  while (mounted.length) unmount(mounted.pop()!);
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

/** The record that would be saved now (after the store has written). */
async function savedTheme(): Promise<Theme> {
  prefs.flush();
  await new Promise((r) => setTimeout(r, 0));
  const last = saved.at(-1);
  expect(last, "something was saved").toBeTruthy();
  return last!.theme;
}

describe("P-18 the new stock look", () => {
  it("uses the stock tokens as the fallback of every look rule, and the accent nowhere in them", () => {
    const rules: Record<string, string[]> = {
      "components/Knob.svelte": ["var(--knob-color, var(--look-lit))", "var(--knob-pointer, var(--look-pointer))"],
      "components/InputStrip.svelte": [
        "var(--btn-a, var(--look-lit))",
        "var(--btn-b, var(--look-lit))",
        "var(--btn-mute, var(--look-lit))",
        "var(--btn-solo, var(--look-lit))",
      ],
      "components/BusStrip.svelte": ["var(--btn-mute, var(--look-lit))"],
      "components/KnobRow.svelte": ["var(--btn-color, var(--look-lit))", "var(--btn-eq, var(--look-lit))", "var(--btn-dyn, var(--look-lit))"],
      "components/ColorsPanel.svelte": [
        "var(--btn-a, var(--look-lit))",
        "var(--btn-b, var(--look-lit))",
        "var(--btn-mute, var(--look-lit))",
        "var(--btn-solo, var(--look-lit))",
        "var(--btn-dyn, var(--look-lit))",
        "var(--btn-eq, var(--look-lit))",
        "var(--btn-color, var(--look-lit))",
      ],
    };
    for (const [file, want] of Object.entries(rules)) {
      const text = src(file);
      for (const w of want) expect(text, `${file} has ${w}`).toContain(w);
      expect(text, `${file}: no look property falls back to the accent`).not.toMatch(/var\(--(?:knob-color|knob-pointer|btn-[a-z]+), var\(--(?:accent|mute|solo|text-1)\)\)/);
    }
  });

  it("lights M and S in the lit-routing recipe, with no stock ink and no solid fill", () => {
    // Every file that styles a lit M or S: the same recipe as the lit A1 (chapter 50 §1.5, §4.8).
    const recipe = ["color-mix(in srgb, var(--lit) 14%, transparent)", "color: var(--lit);", "border-color: var(--lit);"];
    for (const file of ["components/InputStrip.svelte", "components/BusStrip.svelte"]) {
      const text = src(file);
      const rule = text.match(/\.mute\.lit[^{]*\{[^}]*\}/)?.[0] ?? "";
      for (const r of recipe) expect(rule, `${file} lit M uses ${r}`).toContain(r);
      expect(text, file).toMatch(/\.mute\.lit\s*\{[^}]*--lit: var\(--btn-mute, var\(--look-lit\)\);/);
    }
    expect(src("components/InputStrip.svelte")).toMatch(/\.solo\.lit\s*\{[^}]*--lit: var\(--btn-solo, var\(--look-lit\)\);/);
    // The stock M, with nothing set, and an explicit #00BA69 M look the same: the same colour, no ink to differ by.
    const explicit = lookVars({ ...stockTheme(), buttonMute: "#00BA69" });
    expect(explicit["--btn-mute"]).toBe("#00BA69");
    expect(lookVars(stockTheme())["--btn-mute"]).toBeUndefined();
  });

  it("lights COLOR, EQ and DYN in the lit-routing recipe", () => {
    const text = src("components/KnobRow.svelte");
    expect(text).toMatch(/\.colortab\.on,\s*\.plate\.eq\.on,\s*\.plate\.dyn\.on\s*\{[^}]*color-mix\(in srgb, var\(--lit\) 14%, transparent\)[^}]*color: var\(--lit\);[^}]*border-color: var\(--lit\);/);
  });

  it("shows the 75-entry blend when no palette is set, and for anything that is not 75 valid colours", () => {
    const want = blend();
    expect(stockPalette()).toEqual(want);
    expect(want[0]).toBe("#00BA69");
    expect(want[1]).toBe("#02B76A");
    expect(want[37]).toBe("#475D91");
    expect(want[73]).toBe("#8B03B7");
    expect(want[74]).toBe("#8D00B8");
    expect(stockPalette()).not.toEqual(classicPalette());

    applyTheme(stockTheme());
    expect(ledColors()).toEqual(want);
    expect(ledColors("s:1")).toEqual(want);
    applyTheme({ ...stockTheme(), ledColors: want.slice(0, 74) });
    expect(ledColors()).toEqual(want);
    applyTheme({ ...stockTheme(), ledColors: [...want.slice(0, 74), "not a colour"] });
    expect(ledColors()).toEqual(want);
    expect(prefs.ledsFor(null)).toEqual(want);
  });

  it("stores the stock palette app-wide as empty, a column's whatever it was given", () => {
    prefs.setLeds(null, stockPalette());
    expect(prefs.theme.ledColors).toEqual([]);
    prefs.setLeds(null, classicPalette());
    expect(prefs.theme.ledColors).toEqual(classicPalette());
    prefs.setLeds("in:Mic", stockPalette());
    expect(prefs.theme.columns["in:Mic"]!.ledColors).toEqual(stockPalette());
  });

  it("shows the stock colours on every swatch of the panel", () => {
    const root = renderPanel();
    const buttons = swatches(root);
    expect(buttons.map((s) => s.label)).toEqual(["A BUSES", "B BUSES", "MUTE", "SOLO", "DYN", "EQ", "COLOR"]);
    for (const s of buttons) expect(s.shows, s.label).toBe("#00BA69");

    click(buttonByText(root, "KNOBS"));
    expect(swatches(root)).toEqual([
      { label: "RING", shows: "#00BA69" },
      { label: "POINTER", shows: "#B4B4B4" },
    ]);
    click(buttonByText(root, "METERS"));
    expect(swatches(root)).toEqual([
      { label: "BOTTOM", shows: "#00BA69" },
      { label: "TOP", shows: "#8D00B8" },
    ]);
  });

  it("changes every swatch, and RESET on each tab puts everything back to unset", async () => {
    const root = renderPanel();
    const edit = (label: string, hex: string) => {
      click(swatch(root, label));
      pick(root, hex);
    };
    for (const l of ["A BUSES", "B BUSES", "MUTE", "SOLO", "DYN", "EQ", "COLOR"]) edit(l, "#123456");
    click(buttonByText(root, "KNOBS"));
    edit("RING", "#654321");
    edit("POINTER", "#FEDCBA");
    click(buttonByText(root, "METERS"));
    click(buttonByText(root, "RAINBOW"));
    expect(prefs.theme.ledColors).toHaveLength(75);

    click(buttonByText(root, "RESET"));
    click(buttonByText(root, "KNOBS"));
    click(buttonByText(root, "RESET"));
    click(buttonByText(root, "BUTTONS"));
    click(buttonByText(root, "RESET"));

    const t = await savedTheme();
    for (const f of COLOR_FIELDS) expect(t[f] ?? null, f).toBeNull();
    expect(t.ledColors).toEqual([]);
    expect(prefs.ledsFor(null)).toEqual(stockPalette());
    click(buttonByText(root, "BUTTONS"));
    for (const s of swatches(root)) expect(s.shows, s.label).toBe("#00BA69");
  });
});

describe("P-19 DYN, EQ and COLOR colours in the Colors panel", () => {
  const lookIn = (col: string) => prefs.theme.columns[col];

  it("lists the three swatches after SOLO and a demo grid with their buttons", () => {
    const root = renderPanel();
    expect(swatches(root).map((s) => s.label)).toEqual(["A BUSES", "B BUSES", "MUTE", "SOLO", "DYN", "EQ", "COLOR"]);
    const demo = [...root.querySelectorAll(".dgrid .dbtn")].map((b) => b.textContent!.trim());
    expect(demo).toEqual(["A1", "B1", "A2", "B2", "M", "S", "DYN", "EQ", "COLOR"]);
    // COLOR spans both columns of the grid.
    expect(src("components/ColorsPanel.svelte")).toMatch(/\.dbtn\.color\s*\{\s*grid-column:\s*1 \/ -1;/);
  });

  it("sets DYN app-wide, EQ for one column, copies, uses all, resets, and moves a column's colour on a rename", async () => {
    const root = renderPanel();

    // DYN app-wide.
    click(swatch(root, "DYN"));
    pick(root, "#FF0000");
    expect(prefs.theme.buttonDyn).toBe("#FF0000");
    expect(lookOf(prefs.theme, "in:Mic").buttonDyn).toBe("#FF0000");
    expect(lookOf(prefs.theme, "bus:Stream").buttonDyn).toBe("#FF0000");
    expect(document.documentElement.style.getPropertyValue("--btn-dyn").toUpperCase()).toBe("#FF0000");
    expect((await savedTheme()).buttonDyn).toBe("#FF0000");

    // EQ for in:Mic only.
    click(buttonByText(root, "INDIVIDUAL SLIDERS ▾"));
    click(must([...document.querySelectorAll<HTMLElement>('[role="menuitemradio"]')].find((b) => b.textContent?.includes("Mic")), "Mic in the chooser"));
    click(swatch(root, "EQ"));
    pick(root, "#0000FF");
    expect(lookIn("in:Mic")!.buttonEq).toBe("#0000FF");
    expect(swatch(root, "EQ").querySelector(".swh")!.textContent!.trim()).toBe("#0000FF");
    expect(swatch(root, "DYN").querySelector(".swh")!.textContent!.trim()).toBe("ALL");
    expect(swatch(root, "COLOR").querySelector(".swh")!.textContent!.trim()).toBe("ALL");
    expect(columnVars(prefs.theme, "in:Mic")).toEqual({ "--btn-eq": "#0000FF" });
    expect(columnVars(prefs.theme, "in:Music")).toEqual({});
    expect(lookOf(prefs.theme, "in:Music").buttonEq).toBeNull();
    expect((await savedTheme()).columns["in:Mic"]!.buttonEq).toBe("#0000FF");

    // COPY on COLOR lists DYN, EQ and COLOR's neighbours after SOLO, with hex values.
    click(swatch(root, "COLOR"));
    click(buttonByText(root, "COPY ▾"));
    const rows = [...document.querySelectorAll<HTMLElement>(".mi .mlbl")].map((e) => e.textContent!.trim());
    const buttonsGroup = rows.slice(0, rows.indexOf("RING"));
    expect(buttonsGroup).toEqual(["A BUSES", "B BUSES", "MUTE", "SOLO", "DYN", "EQ"]);
    const eqRow = must([...document.querySelectorAll<HTMLElement>(".mi")].find((e) => e.querySelector(".mlbl")?.textContent?.trim() === "EQ"), "EQ row");
    expect(eqRow.querySelector(".mhex")!.textContent!.trim()).toBe("#0000FF");
    click(eqRow);
    expect(lookIn("in:Mic")!.buttonColor).toBe("#0000FF");

    // Renaming in:Mic to Vox moves its own colours.
    prefs.renameColumn("in:Mic", "in:Vox");
    expect(lookIn("in:Vox")!.buttonEq).toBe("#0000FF");
    expect(lookIn("in:Mic")).toBeUndefined();
    prefs.renameColumn("in:Vox", "in:Mic");

    // USE ALL makes the column follow the app-wide colours again; its look is dropped when nothing else is set.
    click(swatch(root, "EQ"));
    click(buttonByText(root, "USE ALL"));
    expect(lookIn("in:Mic")).toBeUndefined();
    expect(swatch(root, "EQ").querySelector(".swh")!.textContent!.trim()).toBe("ALL");

    // RESET with "All sliders".
    click(buttonByText(root, "Mic ▾"));
    click(must([...document.querySelectorAll<HTMLElement>('[role="menuitemradio"]')].find((b) => b.textContent?.includes("All sliders")), "All sliders"));
    click(buttonByText(root, "RESET"));
    const t = await savedTheme();
    for (const f of BUTTON_FIELDS) expect(t[f] ?? null, f).toBeNull();
    expect(document.documentElement.style.getPropertyValue("--btn-dyn")).toBe("");
    for (const s of swatches(root)) expect(s.shows, s.label).toBe("#00BA69");
  });

  it("treats an absent field exactly as null (kept literals, older records)", () => {
    const legacy = {
      knobColor: null,
      knobPointer: null,
      buttonA: null,
      buttonB: null,
      buttonMute: null,
      buttonSolo: null,
      ledColors: [] as string[],
    };
    const theme: Theme = { ...legacy, meterBottom: null, meterTop: null, columns: { "in:Mic": { ...legacy, buttonSolo: "#0000FF" }, "in:Gone": { ...legacy } } };
    expect(lookOf(theme, "in:Mic")).toMatchObject({ buttonDyn: null, buttonEq: null, buttonColor: null, buttonSolo: "#0000FF" });
    expect(lookVars(theme)).toEqual({});
    // Setting then clearing a new field on a look that lacked it leaves nothing behind.
    const set = withColor(theme, "in:Gone", "buttonEq", "#123456");
    expect(set.columns["in:Gone"]!.buttonEq).toBe("#123456");
    expect(withColor(set, "in:Gone", "buttonEq", null).columns["in:Gone"]).toBeUndefined();
    // A look whose only colour is a new one is kept.
    expect(withColor(theme, "bus:Main", "buttonColor", "#8844ff").columns["bus:Main"]!.buttonColor).toBe("#8844FF");
  });
});

describe("P-20 M and S light like every other button", () => {
  /** The declarations of the first rule in `text` whose selector matches `selector`. */
  const rule = (text: string, selector: RegExp): string =>
    [...text.matchAll(new RegExp(`${selector.source}\\s*\\{([^}]*)\\}`, "g"))].map((m) => m[1]).join("\n");

  it("gives a lit M and S the fill, border and text rules of a lit A1, in the column and the bus", () => {
    const input = src("components/InputStrip.svelte");
    const bus = src("components/BusStrip.svelte");
    // The lit A1 recipe: fill 14 % of the lit colour, text and border the lit colour.
    const a1 = rule(input, /\.route\.lit/);
    expect(a1).toContain("background: color-mix(in srgb, var(--lit) 14%, transparent);");
    expect(a1).toContain("color: var(--lit);");
    expect(a1).toContain("border-color: var(--lit);");
    // M and S share those three declarations with A1 (a shared or an identical rule).
    const mAndS = rule(input, /\.mute\.lit,\s*\.solo\.lit/);
    for (const d of ["background: color-mix(in srgb, var(--lit) 14%, transparent);", "color: var(--lit);", "border-color: var(--lit);"]) expect(mAndS, d).toContain(d);
    expect(rule(input, /\.mute\.lit/)).toContain("--lit: var(--btn-mute, var(--look-lit));");
    expect(rule(input, /\.solo\.lit/)).toContain("--lit: var(--btn-solo, var(--look-lit));");
    // The bus column's M, in the full layout and as the Mini row's button.
    const busM = rule(bus, /\.mute\.lit/);
    expect(busM).toContain("--lit: var(--btn-mute, var(--look-lit));");
    expect(busM).toContain("background: color-mix(in srgb, var(--lit) 14%, transparent);");
    expect(busM).toContain("color: var(--lit);");
    expect(busM).toContain("border-color: var(--lit);");
    // The Colors panel's demo M and S follow the same recipe, alongside DYN, EQ and COLOR.
    const panel = src("components/ColorsPanel.svelte");
    const demo = rule(panel, /\.dbtn\.m\.active,\s*\.dbtn\.s\.active,[^{]*/);
    expect(demo).toContain("background: color-mix(in srgb, var(--lit) 14%, transparent);");
    expect(demo).toContain("border-color: var(--lit);");
    expect(demo).toContain("color: var(--lit);");
    expect(rule(panel, /\.dbtn\.m\.active/)).toContain("--lit: var(--btn-mute, var(--look-lit));");
    expect(rule(panel, /\.dbtn\.s\.active/)).toContain("--lit: var(--btn-solo, var(--look-lit));");
  });

  it("has no lit-solid fill and reads no ink property in any rebuilt component or stylesheet", () => {
    for (const [file, text] of Object.entries(SOURCES)) {
      expect(text, `${file} reads no ink`).not.toMatch(/--btn-(?:mute|solo)-ink/);
      expect(text, `${file}: no stock-ink literal`).not.toMatch(/#1A0506|#1A1002/i);
      expect(text, `${file}: no lit-solid fill`).not.toMatch(/background: var\(--btn-(?:mute|solo)[,)]/);
    }
  });

  it("is not moved by the ink properties, which only the kept looks module sets", () => {
    // A set M colour still sets its own property and (kept code, unchanged) its ink; nothing rebuilt reads the ink.
    const vars = lookVars({ ...stockTheme(), buttonMute: "#FF0000" });
    expect(vars["--btn-mute"]).toBe("#FF0000");
    document.documentElement.style.setProperty("--btn-mute-ink", "#00FF00");
    document.documentElement.style.setProperty("--btn-solo-ink", "#00FF00");
    try {
      expect(Object.values(SOURCES).some((t) => t.includes("-ink"))).toBe(false);
    } finally {
      document.documentElement.style.removeProperty("--btn-mute-ink");
      document.documentElement.style.removeProperty("--btn-solo-ink");
    }
  });

  it("leaves --mute and --solo to their other roles", () => {
    // The tokens themselves (`--mute` #E5484D, `--solo` #FFB224) are in app.css, which vitest stubs to empty: checked by hand.
    expect(src("components/TopBar.svelte")).toMatch(/\.win\.close:hover\s*\{[^}]*background: var\(--mute\)/);
    expect(src("components/ContextMenu.svelte")).toContain("color: var(--mute);");
  });
});
