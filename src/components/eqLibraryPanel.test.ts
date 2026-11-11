// @vitest-environment jsdom
/** Chapter 90 P-44, P-46, P-47 and P-48: the EQ panel's header (SAVE, the
 *  reset icon), its presets menu with the built-in library (lists, search,
 *  stars, favourites), the list's scrolling, and the automatic game preset
 *  (chapter 50 §4.12, chapter 30 §5.13; owner decisions, 2026-11-11). Nothing
 *  here reads a configuration directory or a sound server. */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync, mount, unmount } from "svelte";
import { appState, clone, strip } from "../test/fixtures";
import { ipc } from "../lib/ipc";
import { eqLibrary, forgetGames, watchGames } from "../lib/state/eqLibrary.svelte";
import { mixer, stripNode } from "../lib/state/mixer.svelte";
import { prefs } from "../lib/state/prefs.svelte";
import { ui } from "../lib/state/ui.svelte";
import { EQ_PANEL_DEFAULTS } from "../lib/utils/eq";
import { libraryPresets, searchLibrary, type LibraryPreset } from "../lib/utils/eqLibrary";
import { panelBands, sameBands } from "../lib/utils/eqPresets";
import type { AvailableApp, UiPrefs } from "../lib/types";
import EqPanel from "./EqPanel.svelte";
import source from "./EqPanel.svelte?raw";

const mounted: Array<Record<string, unknown>> = [];
const STRIP = 2;

const must = <T,>(el: T | null | undefined, what: string): T => {
  expect(el, `${what} is on screen`).toBeTruthy();
  return el!;
};
const click = (el: Element) => {
  el.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
  flushSync();
};
const type = (input: HTMLInputElement, text: string) => {
  input.value = text;
  input.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
};
const key = (target: EventTarget, k: string) => {
  target.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true }));
  flushSync();
};
const header = () => must(document.querySelector("header"), "the panel's header");
const plate = (text: string) => must([...header().querySelectorAll("button")].find((b) => b.textContent?.trim() === text), `the ${text} plate`);
const presetsPlate = () => must(header().querySelector<HTMLButtonElement>("button.presets"), "the PRESETS plate");
const tabs = () => [...document.querySelectorAll<HTMLButtonElement>(".libtabs button")];
const tab = (text: string) => must(tabs().find((b) => b.textContent?.trim() === text), `the ${text} button`);
const rows = () => [...document.querySelectorAll<HTMLElement>(".librow")];
const names = () => rows().map((r) => r.querySelector(".nm")!.textContent!.trim());
const search = () => must(document.querySelector<HTMLInputElement>(".libsearch input"), "the search field");
const eq = () => mixer.strip(STRIP)!.eq;

function open() {
  const root = document.createElement("div");
  document.body.append(root);
  ui.eqStrip = STRIP;
  mounted.push(mount(EqPanel, { target: root, props: { strip: STRIP } }));
  flushSync();
}
function shut() {
  while (mounted.length) unmount(mounted.pop()!);
  document.body.innerHTML = "";
}

beforeEach(() => {
  const s = clone(appState());
  mixer.strips = s.strips;
  mixer.buses = s.buses;
  mixer.devices = s.devices;
  mixer.order = s.order!;
  mixer.apps = [];
  mixer.connected = true;
  localStorage.clear();
  eqLibrary.favourites = [];
  eqLibrary.autoGames = true;
  eqLibrary.lastAuto = null;
  forgetGames();
  prefs.eqPresets = [];
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  vi.stubGlobal("requestAnimationFrame", (f: FrameRequestCallback) => (f(0), 0));
  // The graph's canvas: jsdom draws nothing.
  const ctx = new Proxy({}, { get: (_t, p) => (p === "measureText" ? () => ({ width: 0 }) : p === "createLinearGradient" ? () => ({ addColorStop() {} }) : () => {}), set: () => true });
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(ctx as never);
  vi.spyOn(ipc, "setUiPrefs").mockImplementation(async (p: UiPrefs) => p);
});

afterEach(() => {
  shut();
  ui.eqStrip = null;
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe("P-44 the presets menu with the library", () => {
  it("five buttons, lists, search, stars, favourites and applying a preset", () => {
    expect(eq().enabled).toBe(false);
    open();
    click(presetsPlate());
    const menu = must(document.querySelector<HTMLElement>(".libtabs")?.closest<HTMLElement>(".menu"), "the presets menu");
    expect(menu.style.width).toBe("330px");
    expect(tabs().map((b) => b.textContent!.trim())).toEqual(["FAVORITES", "CHAT", "GAMES", "MIC", "MUSIC"]);
    expect(rows()).toHaveLength(0);

    // GAMES opens its list with the switch on; pressed again it closes.
    click(tab("GAMES"));
    expect(rows()).toHaveLength(343);
    expect(must(document.querySelector('[role="switch"]'), "the switch").getAttribute("aria-checked")).toBe("true");
    expect(source).toMatch(/\.librows\s*\{[^}]*max-height:\s*240px/);
    click(tab("GAMES"));
    expect(rows()).toHaveLength(0);

    // One list open at most; the search wants every word, in any case.
    click(tab("CHAT"));
    expect(tabs().filter((b) => b.classList.contains("on")).map((b) => b.textContent!.trim())).toEqual(["CHAT"]);
    expect(document.querySelector('[role="switch"]')).toBeNull();
    const chat = libraryPresets("chat");
    expect(names()).toEqual(chat.map((p) => p.name));
    type(search(), "VOICE");
    expect(names()).toEqual(searchLibrary(chat, "voice").map((p) => p.name));
    for (const n of names()) expect(n.toLowerCase()).toContain("voice");
    click(must(document.querySelector(".libsearch .clear"), "the clear button"));
    expect(names()).toHaveLength(chat.length);

    // With no list open, typing searches every list and names each row's list.
    click(tab("CHAT"));
    type(search(), "rust");
    expect(rows().length).toBeGreaterThan(0);
    for (const r of rows()) {
      expect(r.querySelector(".nm")!.textContent!.toLowerCase()).toContain("rust");
      expect(["CHAT", "GAMES", "MIC", "MUSIC"]).toContain(r.querySelector(".cat")!.textContent!.trim());
    }

    // The star fills, is kept, and the menu stays open.
    const hit = must(rows().find((r) => r.querySelector(".cat")!.textContent!.trim() === "GAMES"), "a GAMES hit");
    const name = hit.querySelector(".nm")!.textContent!.trim();
    click(must(hit.querySelector(".star"), "its star"));
    expect(must(rows().find((r) => r.querySelector(".nm")!.textContent!.trim() === name), "the row").querySelector(".star")!.getAttribute("aria-pressed")).toBe("true");
    expect(source).toMatch(/\.star\.on\s*\{[^}]*color:\s*var\(--solo/);
    expect(JSON.parse(localStorage.getItem("cachyq.eqLibrary.favourites")!)).toEqual([`games/${name}`]);
    expect(document.querySelector(".libtabs")).toBeTruthy();

    type(search(), "");
    click(tab("FAVORITES"));
    expect(names()).toEqual([name]);
    expect(rows()[0]!.querySelector(".cat")!.textContent!.trim()).toBe("GAMES");

    // "Reload": the panel is built afresh; the favourite is still there.
    shut();
    open();
    click(presetsPlate());
    click(tab("FAVORITES"));
    expect(names()).toEqual([name]);

    // Pressing a name applies it: bands replaced, the rest kept, EQ on, menu closed.
    const preset = libraryPresets("games").find((p) => p.name === name)!;
    const before = clone(eq().bands);
    const others = before.length - panelBands(before).length;
    click(must(rows()[0]!.querySelector(".pname"), "the preset's name"));
    expect(eq().enabled).toBe(true);
    expect(sameBands(panelBands(eq().bands), preset.bands)).toBe(true);
    expect(eq().bands.length - panelBands(eq().bands).length).toBe(others);
    expect(document.querySelector(".libtabs")).toBeNull();

    // Reopened, that row is shown selected; the person's presets follow.
    click(presetsPlate());
    expect(tab("FAVORITES").classList.contains("on"), "the list that was open is still open").toBe(true);
    expect(rows()[0]!.querySelector(".pname")!.classList.contains("selected")).toBe(true);
    const menuNow = must(document.querySelector(".libtabs")?.closest(".menu"), "the menu");
    expect(menuNow.querySelector(".librows + .msep")).toBeTruthy();
    expect(menuNow.querySelector(".mlabel")!.textContent).toBe("EQ presets");
  });
});

describe("P-46 the automatic game preset", () => {
  const band = (freqHz: number): LibraryPreset["bands"] => EQ_PANEL_DEFAULTS.map((b, i) => ({ ...b, gainDb: i === 1 ? 3 : 0, freqHz: i === 1 ? freqHz : b.freqHz }));
  const games: LibraryPreset[] = [
    { name: "Rust", bands: band(300) },
    { name: "Rocket League", bands: band(500) },
    { name: "League of Legends", bands: band(700) },
    { name: "Flat", bands: band(400) },
    { name: "Custom", bands: band(400) },
    { name: "Counter-Strike 2", bands: band(900) },
  ];
  const GAME = 11;
  const CHAT = 12;
  const app = (id: string, label: string, to: number, playing = true): AvailableApp => ({ id, label, playing, recording: false, playbackTarget: stripNode(to), recordTarget: null });
  const step = (apps: AvailableApp[]) => {
    mixer.apps = apps;
    watchGames(games);
  };
  const untouched = (id: number) => expect(mixer.strip(id)!.eq.enabled).toBe(false);

  it("applies a game's preset once, when it starts, and never at start", () => {
    mixer.strips = [strip(GAME, "Game"), strip(CHAT, "Chat")];
    const rust = app("rust", "RustClient", GAME);
    const rocket = app("rocket", "RocketLeague", GAME);

    step([rust]); // already playing when the app starts
    untouched(GAME);
    expect(eqLibrary.lastAuto).toBeNull();

    step([rust, rocket]);
    expect(mixer.strip(GAME)!.eq.enabled).toBe(true);
    expect(sameBands(panelBands(mixer.strip(GAME)!.eq.bands), games[1]!.bands)).toBe(true);
    expect(eqLibrary.lastAuto).toEqual({ app: "RocketLeague", preset: "Rocket League", strip: "Game" });

    // Pause and play again: nothing more.
    const off = () => mixer.setEq(GAME, { ...mixer.strip(GAME)!.eq, enabled: false });
    off();
    step([rust, { ...rocket, playing: false }]);
    step([rust, rocket]);
    untouched(GAME);

    // Leaves the list and comes back playing: applied again.
    step([rust]);
    step([rust, rocket]);
    expect(mixer.strip(GAME)!.eq.enabled).toBe(true);

    // No preset is called "League" alone.
    step([rust, rocket, app("lol", "LeagueClient", CHAT)]);
    untouched(CHAT);

    // Switched off: nothing, and the choice is kept.
    eqLibrary.setAutoGames(false);
    expect(localStorage.getItem("cachyq.eqLibrary.autoGames")).toBe("false");
    off();
    step([rust, rocket, app("rust2", "RustClient", GAME)]);
    untouched(GAME);
  });

  it("the GAMES list shows what was last applied", () => {
    eqLibrary.lastAuto = { app: "RocketLeague", preset: "Rocket League", strip: "Game" };
    open();
    click(presetsPlate());
    click(tab("GAMES"));
    expect(must(document.querySelector(".autonote"), "the Last line").textContent).toBe("Last: Rocket League → Game");
  });
});

describe("P-47 the library list's scrolling", () => {
  it("fits under the menu, scrolls on the wheel, starts at the top again", () => {
    // jsdom lays nothing out: the menu is 400 px tall from y = 130, the list
    // 240 px of it, in a window 428 px tall at UI zoom 1.
    const height = (el: HTMLElement) => (el.classList.contains("menu") ? 400 : el.classList.contains("librows") ? 240 : 0);
    vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockImplementation(function (this: HTMLElement) {
      return height(this);
    });
    vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockImplementation(function (this: HTMLElement) {
      return height(this);
    });
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      const h = height(this);
      return { x: 0, y: 130, top: 130, left: 0, right: 330, bottom: 130 + h, width: 330, height: h, toJSON() {} } as DOMRect;
    });
    vi.stubGlobal("innerHeight", 428);
    open();
    click(presetsPlate());
    click(tab("GAMES"));
    const list = must(document.querySelector<HTMLElement>(".librows"), "the list");
    // Room: 428 − 8 − 130 = 290 under the menu's top, less its other 160 px.
    expect(list.style.maxHeight).toBe("130px");

    const wheel = (init: WheelEventInit) => {
      const e = new WheelEvent("wheel", { bubbles: true, cancelable: true, deltaMode: 1, deltaY: 3, ...init });
      const outer = vi.fn();
      document.body.addEventListener("wheel", outer, { once: true });
      list.dispatchEvent(e);
      document.body.removeEventListener("wheel", outer);
      return { prevented: e.defaultPrevented, reachedOutside: outer.mock.calls.length > 0 };
    };
    for (const n of [1, 2, 3]) {
      expect(wheel({})).toEqual({ prevented: true, reachedOutside: false });
      expect(list.scrollTop).toBe(72 * n);
    }
    expect(wheel({ ctrlKey: true })).toEqual({ prevented: false, reachedOutside: true });
    expect(list.scrollTop).toBe(216);

    // A taller window: the list grows, to 240 px at most.
    vi.stubGlobal("innerHeight", 500);
    window.dispatchEvent(new Event("resize"));
    expect(list.style.maxHeight).toBe("202px");
    vi.stubGlobal("innerHeight", 900);
    window.dispatchEvent(new Event("resize"));
    expect(list.style.maxHeight).toBe("240px");
    // A very short one: 72 px at least.
    vi.stubGlobal("innerHeight", 200);
    window.dispatchEvent(new Event("resize"));
    expect(list.style.maxHeight).toBe("72px");

    click(tab("MUSIC"));
    expect(must(document.querySelector<HTMLElement>(".librows"), "the list").scrollTop).toBe(0);
    click(tab("GAMES"));
    expect(must(document.querySelector<HTMLElement>(".librows"), "the list").scrollTop).toBe(0);

    // The scrollbar shows on the menu's own shade.
    expect(source).toMatch(/\.librows\s*\{[^}]*overflow-y:\s*scroll/);
    expect(source).toMatch(/\.librows::-webkit-scrollbar\s*\{[^}]*width:\s*8px/);
    expect(source).toMatch(/\.librows::-webkit-scrollbar-thumb\s*\{[^}]*background:\s*var\(--text-3\)/);
  });
});

describe("P-48 the header: SAVE and the reset icon", () => {
  it("order, the SAVE menu, the two menus, the reset icon, Escape", () => {
    open();
    click(plate("+ BAND"));
    click(plate("+ BAND"));
    click(plate("OFF"));
    expect(eq().enabled).toBe(true);
    expect(panelBands(eq().bands)).toHaveLength(6);
    const others = eq().bands.length - 6;

    const controls = [...header().querySelectorAll("button")].map((b) => b.textContent!.trim() || b.getAttribute("aria-label"));
    expect(controls.slice(0, 5)).toEqual(["SAVE", "+ BAND", "PRESETS", "ON", "Reset all bands"]);
    expect(controls).toHaveLength(6); // and the panel's close
    expect(controls).not.toContain("RESET");

    // PRESETS: no save form, and the empty text points at SAVE.
    click(presetsPlate());
    expect(document.querySelector(".saveform")).toBeNull();
    expect(must(document.querySelector(".libtabs")!.closest(".menu")!.querySelector(":scope > .nopresets"), "the empty text").textContent).toBe(
      "None yet — press SAVE to keep the current EQ.",
    );

    // SAVE closes PRESETS and opens its own menu.
    click(plate("SAVE"));
    expect(document.querySelector(".libtabs")).toBeNull();
    const form = must(document.querySelector<HTMLElement>(".saveform"), "the save form");
    expect(form.closest<HTMLElement>(".menu")!.style.width).toBe("230px");
    const field = must(form.querySelector<HTMLInputElement>("input"), "the name field");
    expect(field.placeholder).toBe("EQ 1");
    expect(field.autofocus).toBe(true);
    expect(plate("SAVE").classList.contains("on")).toBe(true);
    // And the other way round.
    click(presetsPlate());
    expect(document.querySelector(".saveform")).toBeNull();
    click(plate("SAVE"));
    expect(document.querySelector(".libtabs")).toBeNull();

    type(must(document.querySelector<HTMLInputElement>(".saveform input"), "the name field"), "Vox");
    key(document.querySelector(".saveform input")!, "Enter");
    expect(prefs.eqPresets.map((p) => p.name)).toEqual(["Vox"]);
    expect(document.querySelector(".saveform")).toBeNull();

    // The reset icon: factory bands, extras gone, EQ still on, its arrow turns.
    const reset = must(header().querySelector<HTMLButtonElement>('button[aria-label="Reset all bands"]'), "the reset icon");
    expect(reset.querySelector("svg")!.classList.contains("spin")).toBe(false);
    click(reset);
    expect(sameBands(panelBands(eq().bands), EQ_PANEL_DEFAULTS.map((b) => ({ ...b })))).toBe(true);
    expect(eq().bands.length).toBe(4 + others);
    expect(eq().enabled).toBe(true);
    expect(reset.querySelector("svg")!.classList.contains("spin")).toBe(true);
    expect(source).toMatch(/prefers-reduced-motion: reduce\)\s*\{\s*\.resetbtn svg\.spin\s*\{\s*animation:\s*none/);

    // Escape closes only the open menu, then the panel.
    click(plate("SAVE"));
    key(window, "Escape");
    expect(document.querySelector(".saveform")).toBeNull();
    expect(ui.eqStrip).toBe(STRIP);
    click(presetsPlate());
    key(window, "Escape");
    expect(document.querySelector(".libtabs")).toBeNull();
    expect(ui.eqStrip).toBe(STRIP);
    key(window, "Escape");
    expect(ui.eqStrip).toBeNull();
  });
});

describe("P-49 the current-preset box", () => {
  it("names the preset in force, a person's first, and follows every edit", () => {
    open();
    const panel = must(document.querySelector<HTMLElement>(".panel"), "the panel");
    expect(panel.style.width).toBe("540px");
    const box = () => must(header().querySelector<HTMLElement>('[aria-label="Current preset"]'), "the box");
    // Left of SAVE, and not a button.
    expect(box().tagName).toBe("DIV");
    expect(box().nextElementSibling!.contains(plate("SAVE"))).toBe(true);

    // A library preset applied from the menu.
    click(presetsPlate());
    click(tab("MUSIC"));
    const first = libraryPresets("music")[0]!;
    click(must(rows()[0]!.querySelector(".pname"), "the first MUSIC preset"));
    expect(box().textContent!.trim()).toBe(first.name);
    expect(box().title).toBe(`Preset: ${first.name}`);
    expect(box().classList.contains("none")).toBe(false);
    expect(presetsPlate().textContent!.trim()).toBe("PRESETS");
    expect(presetsPlate().classList.contains("on")).toBe(false);

    // The person's own preset with the same bands comes first.
    click(plate("SAVE"));
    type(must(document.querySelector<HTMLInputElement>(".saveform input"), "the name field"), "Vox");
    key(document.querySelector(".saveform input")!, "Enter");
    expect(box().textContent!.trim()).toBe("Vox");
    expect(presetsPlate().textContent!.trim()).toBe("PRESETS");
    expect(presetsPlate().classList.contains("on")).toBe(true);

    // An edit: no preset matches any more.
    click(plate("+ BAND"));
    expect(box().textContent!.trim()).toBe("NO PRESET");
    expect(box().title).toBe("The EQ matches no preset");
    expect(box().classList.contains("none")).toBe(true);
    expect(presetsPlate().classList.contains("on")).toBe(false);
  });
});
