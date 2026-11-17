// @vitest-environment jsdom
/** Chapter 90 P-37, P-41 and P-42 (interface side): the MAIN APP tab, the DIM
 *  row under the header and what they put on the page, with the preferences
 *  store talking to a spy; and P-40 and the dim rules, read from the
 *  components' own styles. */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, unmount } from "svelte";
import { stubCanvas } from "../test/canvas";
import { appState, clone } from "../test/fixtures";
import { ipc } from "../lib/ipc";
import { mixer } from "../lib/state/mixer.svelte";
import { prefs } from "../lib/state/prefs.svelte";
import { applyTheme } from "../lib/state/theme";
import { ui } from "../lib/state/ui.svelte";
import { stockTheme } from "../lib/utils/looks";
import { DIM_DEFAULT, MAIN_DEFAULT, MAIN_TOKENS, dimFactor, mainTokens } from "../lib/utils/mainColor";
import type { UiPrefs } from "../lib/types";
import ColorsPanel from "./ColorsPanel.svelte";
// The components' own source text, for the style checks.
import busStripSrc from "./BusStrip.svelte?raw";
import faderSrc from "./Fader.svelte?raw";
import inputStripSrc from "./InputStrip.svelte?raw";
import knobSrc from "./Knob.svelte?raw";
import knobRowSrc from "./KnobRow.svelte?raw";
import meterSrc from "./Meter.svelte?raw";

const mounted: Array<Record<string, unknown>> = [];
let saved: UiPrefs[] = [];
const rootStyle = () => document.documentElement.style;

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
function pick(root: ParentNode, hex: string) {
  const input = must(root.querySelector<HTMLInputElement>('input[aria-label="Hex colour"]'), "hex field");
  input.value = hex;
  input.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}
function dimTo(root: ParentNode, percent: number) {
  const slider = must(root.querySelector<HTMLInputElement>(".dimrow input[type=range]"), "the DIM slider");
  slider.value = String(percent);
  slider.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}
async function writes(): Promise<UiPrefs[]> {
  await vi.advanceTimersByTimeAsync(400);
  return saved.splice(0);
}
function open(tab: "buttons" | "knobs" | "meters" | "main" = "buttons") {
  ui.colorsNav = { tab, target: tab === "buttons" ? "buttons" : tab === "knobs" ? "ring" : tab === "meters" ? "bottom" : "main", column: null };
  const root = document.createElement("div");
  document.body.append(root);
  mounted.push(mount(ColorsPanel, { target: root, props: {} }));
  flushSync();
  return root;
}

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
  applyTheme(stockTheme());
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe("P-37 the MAIN APP tab and the DIM row", () => {
  it("has three tabs (BUTTONS & KNOBS one of them), no title, and the DIM row under the header on every tab, with no tooltip", () => {
    const root = open();
    const tabs = [...root.querySelectorAll('[role="tab"]')].map((b) => b.textContent!.trim());
    expect(tabs).toEqual(["BUTTONS & KNOBS", "METERS", "MAIN APP"]);
    expect(root.querySelector(".title"), "no COLORS title").toBeNull();
    expect(must(root.querySelector("header"), "the header").textContent).not.toMatch(/COLORS/);
    for (const tab of tabs) {
      click(buttonByText(root, tab));
      const row = must(root.querySelector(".dimrow"), `the DIM row on ${tab}`);
      expect(root.querySelectorAll(".dimrow")).toHaveLength(1);
      expect(row.previousElementSibling?.tagName, "directly under the header").toBe("HEADER");
      expect(row.hasAttribute("title")).toBe(false);
      expect(row.querySelector(".dimlabel")!.textContent).toBe("DIM");
      expect(row.querySelector(".dimvalue")!.textContent, "the stock dim").toBe("7%");
      const slider = row.querySelector<HTMLInputElement>("input")!;
      expect([slider.min, slider.max, slider.step]).toEqual(["0", "100", "1"]);
    }
  });

  it("edits the one app-wide colour, which recolours the look's tokens", async () => {
    const root = open("main");
    await writes();
    const sw = [...root.querySelectorAll(".sw")];
    expect(sw).toHaveLength(1);
    expect(sw[0]!.querySelector(".swl")!.textContent!.trim()).toBe("MAIN APP");
    expect(sw[0]!.querySelector(".swh")!.textContent!.trim(), "the stock colour").toBe("#3B3D3C");
    expect(rootStyle().getPropertyValue("--accent")).toBe("");

    pick(root, "#4DA3FF");
    expect(prefs.theme.mainColor).toBe("#4DA3FF");
    // At the stock dim of 7 %.
    expect(rootStyle().getPropertyValue("--accent")).toBe(mainTokens("#4DA3FF", 0.07)["--accent"]);
    expect(rootStyle().getPropertyValue("--dim-factor")).toBe("");
    // Not dimmed: the rule's own values (chapter 50 §1.9 vectors).
    dimTo(root, 0);
    expect(rootStyle().getPropertyValue("--accent")).toBe("#70B5FF");
    expect(rootStyle().getPropertyValue("--border-1")).toBe("#00409B");
    expect(rootStyle().getPropertyValue("--bg-0")).toBe("#010306");
    // The near-white text and the colours with controls of their own stay.
    expect(rootStyle().getPropertyValue("--text-1")).toBe("");
    expect(rootStyle().getPropertyValue("--look-lit")).toBe("");
    const out = await writes();
    expect(out.at(-1)!.theme.mainColor).toBe("#4DA3FF");
  });

  it("dims through one factor, and RESET clears the colour and the dim in one write", async () => {
    const root = open("main");
    await writes();
    pick(root, "#4DA3FF");
    dimTo(root, 50);
    expect(prefs.theme.mainDim).toBe(0.5);
    expect(root.querySelector(".dimvalue")!.textContent).toBe("50%");
    expect(rootStyle().getPropertyValue("--dim-factor")).toBe("0.625");
    expect(rootStyle().getPropertyValue("--accent")).toBe("#006FE5");
    dimTo(root, 100);
    expect(rootStyle().getPropertyValue("--dim-factor")).toBe("0.25");
    await writes();

    click(buttonByText(root, "RESET"));
    expect(prefs.theme.mainColor, "the first click only asks").toBe("#4DA3FF");
    click(buttonByText(root, "ARE YOU SURE?"));
    expect(prefs.theme.mainColor ?? null).toBeNull();
    expect(prefs.theme.mainDim ?? null).toBeNull();
    // Back to the stylesheet's stock look: #3B3D3C at 7 %.
    expect(rootStyle().getPropertyValue("--dim-factor")).toBe("");
    expect(rootStyle().getPropertyValue("--accent")).toBe("");
    expect(root.querySelector(".dimvalue")!.textContent).toBe("7%");
    expect(await writes()).toHaveLength(1);
  });

  it("dims the stock colour when no colour is set, keeps a dim of 0, and is app-wide with a column chosen", async () => {
    const root = open("buttons");
    dimTo(root, 100);
    expect(rootStyle().getPropertyValue("--accent")).toBe(mainTokens(MAIN_DEFAULT, 1)["--accent"]);
    expect(prefs.theme.mainColor ?? null).toBeNull();
    // 0 is not unset (unset is the stock 7 %): it is kept, written, and puts 1 over the stylesheet's factor.
    dimTo(root, 0);
    expect(prefs.theme.mainDim).toBe(0);
    expect(root.querySelector(".dimvalue")!.textContent).toBe("0%");
    expect(rootStyle().getPropertyValue("--dim-factor")).toBe("1");
    expect(rootStyle().getPropertyValue("--accent")).toBe(mainTokens(MAIN_DEFAULT, 0)["--accent"]);
    expect((await writes()).at(-1)!.theme.mainDim).toBe(0);
  });

  it("shows the stock colour and dim with nothing set, from the stylesheet alone", () => {
    expect([MAIN_DEFAULT, DIM_DEFAULT]).toEqual(["#3B3D3C", 0.07]);
    applyTheme(stockTheme());
    for (const name of Object.keys(MAIN_TOKENS)) expect(rootStyle().getPropertyValue(name), name).toBe("");
    expect(rootStyle().getPropertyValue("--dim-factor")).toBe("");
    // The stylesheet's stock values are the stock colour at the stock dim
    // (read from the stylesheet itself in P-38 (d), mainColor.test.ts).
    expect(mainTokens(MAIN_DEFAULT, DIM_DEFAULT)).toMatchObject({ "--bg-0": "#030303", "--accent": "#ADAFAE", "--border-1": "#484B4A", "--neon-glow": "#565B59" });
    expect(Math.round(dimFactor(DIM_DEFAULT) * 1000) / 1000).toBe(0.948);
    // A colour set to the stock one, with no dim set, draws the same look.
    applyTheme({ ...stockTheme(), mainColor: MAIN_DEFAULT });
    expect(rootStyle().getPropertyValue("--accent")).toBe("#ADAFAE");
    expect(rootStyle().getPropertyValue("--dim-factor")).toBe("");
  });
});

describe("P-41 the meter lights' status line", () => {
  it("shows no hint while no light is hovered", () => {
    const root = open("meters");
    expect(root.textContent).not.toMatch(/Drag to paint|Shift-drag|Alt-click/);
    const status = must(root.querySelector(".status"), "the status line");
    expect(status.textContent!.trim()).toBe("");
  });
});

describe("P-40 and P-42 the styles, as the components hold them", () => {
  const SOURCES: Record<string, string> = {
    "BusStrip.svelte": busStripSrc,
    "Fader.svelte": faderSrc,
    "InputStrip.svelte": inputStripSrc,
    "Knob.svelte": knobSrc,
    "KnobRow.svelte": knobRowSrc,
    "Meter.svelte": meterSrc,
  };
  const css = (file: string) => SOURCES[file]!;
  const rule = (text: string, selector: string) => {
    const at = text.indexOf(`\n  ${selector} {`);
    expect(at, `${selector} has a rule`).toBeGreaterThanOrEqual(0);
    return text.slice(at, text.indexOf("\n  }", at));
  };

  it("draws the fader caps 30 × 16 and 12 × 16, rounded, with a groove and an index line, in tokens only", () => {
    const fader = css("Fader.svelte");
    const cap = rule(fader, ".handle");
    expect(cap).toMatch(/width: 30px;/);
    expect(cap).toMatch(/height: 16px;/);
    expect(cap).toMatch(/border-radius: 6px;/);
    expect(cap).toMatch(/var\(--track-fill\) 47%,\s*var\(--track-fill\) 53%/);
    expect(cap).toMatch(/repeating-linear-gradient\(to bottom/);
    const line = rule(fader, ".handle::after");
    expect(line).toMatch(/height: 2px;/);
    expect(line).toMatch(/background: var\(--hot-white\);/);
    const flat = rule(fader, ".horizontal .handle");
    expect(flat).toMatch(/width: 12px;/);
    expect(flat).toMatch(/height: 16px;/);
    expect(flat).toMatch(/border-radius: 5px;/);
    expect(rule(fader, ".track")).toMatch(/width: 6px;/);
    expect(rule(fader, ".fader:hover .handle")).toMatch(/brightness\(1\.2\)/);
    expect(rule(fader, ".fader.dragging .handle")).toMatch(/brightness\(1\.3\)/);
    // No literal colours but white and black.
    const style = fader.slice(fader.indexOf("<style>"));
    expect(style.match(/#[0-9a-fA-F]{3,8}\b/g)).toBeNull();
    for (const m of style.matchAll(/rgba?\(([^)]*)\)/g)) expect(m[1]!.replace(/\s/g, "")).toMatch(/^(255,255,255|0,0,0),/);
  });

  it("dims every lit button and the knob by the factor, and leaves the meters alone", () => {
    for (const file of ["InputStrip.svelte", "KnobRow.svelte", "BusStrip.svelte"]) {
      expect(css(file), file).toMatch(/filter: brightness\(var\(--dim-factor, 1\)\);/);
    }
    const knob = css("Knob.svelte");
    expect(knob.match(/calc\(var\(--dim-factor, 1\) \* 100%\), black\)/g)).toHaveLength(4);
    // The meters are not dimmed at all.
    expect(css("Meter.svelte")).not.toMatch(/--dim-factor/);
  });
});
