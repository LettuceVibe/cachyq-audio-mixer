/** The built-in EQ preset library: its four lists and the shape of every preset. */
import { describe, expect, it } from "vitest";
import { EQ_MAX_HZ, EQ_MAX_USER_BANDS, EQ_MIN_HZ } from "./eq";
import { applyPanelBands, panelBands } from "./eqPresets";
import { defaultEqBands } from "./eq";
import { LIBRARY_CATEGORIES, libraryPresets } from "./eqLibrary";

describe("the EQ preset library", () => {
  it("has the four lists, in order, each sorted by name with no name twice", () => {
    expect(LIBRARY_CATEGORIES.map((c) => c.label)).toEqual(["CHAT", "GAMES", "MIC", "MUSIC"]);
    expect(LIBRARY_CATEGORIES.map((c) => libraryPresets(c.key).length)).toEqual([9, 343, 14, 16]);
    for (const c of LIBRARY_CATEGORIES) {
      const names = libraryPresets(c.key).map((p) => p.name);
      expect(new Set(names.map((n) => n.toLowerCase())).size, c.label).toBe(names.length);
      const key = (n: string) => n.toLowerCase();
      expect([...names].sort((a, b) => (key(a) < key(b) ? -1 : key(a) > key(b) ? 1 : 0)), c.label).toEqual(names);
      for (const n of names) expect(n.length > 0 && n.length <= 48, n).toBe(true);
    }
  });

  it("holds every preset as panel bands the equaliser accepts", () => {
    for (const c of LIBRARY_CATEGORIES) {
      for (const p of libraryPresets(c.key)) {
        const where = `${c.label} / ${p.name}`;
        expect(p.bands.length >= 4 && p.bands.length <= EQ_MAX_USER_BANDS, where).toBe(true);
        expect(p.bands.slice(0, 4).map((b) => b.kind), where).toEqual(["low_shelf", "peak", "peak", "high_shelf"]);
        for (const b of p.bands.slice(4)) expect(b.kind, where).toBe("peak");
        for (const b of p.bands) {
          expect(b.freqHz >= EQ_MIN_HZ && b.freqHz <= EQ_MAX_HZ, where).toBe(true);
          expect(Math.abs(b.gainDb) <= 12, where).toBe(true);
          expect(b.q >= 0.1 && b.q <= 10, where).toBe(true);
        }
      }
    }
  });

  it("applies like one of the person's own presets, leaving the voice-colour bands alone", () => {
    const strip = defaultEqBands();
    strip[5] = { kind: "peak", freqHz: 1234, gainDb: 3, q: 2 };
    const afro = libraryPresets("music").find((p) => p.name === "Afrobeats")!;
    expect(afro.bands.slice(1, 3)).toEqual([
      { kind: "peak", freqHz: 150, gainDb: 2, q: 0.707 },
      { kind: "peak", freqHz: 2500, gainDb: 1.5, q: 0.707 },
    ]);
    const out = applyPanelBands(strip, afro.bands);
    expect(out[5]).toEqual(strip[5]);
    expect(panelBands(out)).toEqual(afro.bands);
  });
});

import { favouriteEntries, gamePresetFor, libraryKey, searchLibrary } from "./eqLibrary";

describe("favourites, search and the game match", () => {
  const games = libraryPresets("games");

  it("favourites keep the lists' order and drop keys that no longer exist", () => {
    const chat = libraryPresets("chat")[0]!;
    const got = favouriteEntries([libraryKey("games", games[3]!.name), "games/No Such Preset", libraryKey("chat", chat.name)]);
    expect(got.map((e) => libraryKey(e.category, e.name))).toEqual([libraryKey("chat", chat.name), libraryKey("games", games[3]!.name)]);
  });

  it("search wants every word, in any case; nothing typed gives all", () => {
    const list = [{ name: "Call of Duty: Warzone" }, { name: "Call of Juarez" }, { name: "Apex Legends" }];
    expect(searchLibrary(list, "  ")).toEqual(list);
    expect(searchLibrary(list, "CALL duty").map((e) => e.name)).toEqual(["Call of Duty: Warzone"]);
    expect(searchLibrary(list, "zzz")).toEqual([]);
  });

  it("a program's name finds its game preset, the longest name winning", () => {
    for (const p of games.slice(0, 40)) {
      if (p.name === "Flat" || p.name === "Custom") continue;
      expect(gamePresetFor(p.name), p.name).toBeDefined();
    }
    expect(gamePresetFor("RustClient.exe")?.name).toBe("Rust");
    expect(gamePresetFor("rustdesk")).toBeUndefined();
    expect(gamePresetFor("Flat")).toBeUndefined();
    expect(gamePresetFor("")).toBeUndefined();
    expect(gamePresetFor("Firefox")).toBeUndefined();
    expect(gamePresetFor("pipewire")).toBeUndefined();
  });

  it("P-45: the game match on the spec's names", () => {
    const names = ["Rust", "Rocket League", "League of Legends", "Flat", "Custom", "Counter-Strike 2"].map((name) => ({ name }));
    const m = (app: string) => gamePresetFor(app, names)?.name;
    expect(m("RustClient.exe")).toBe("Rust");
    expect(m("rustdesk")).toBeUndefined();
    expect(m("RocketLeague.exe")).toBe("Rocket League");
    expect(m("LeagueClient")).toBeUndefined();
    expect(m("League of Legends.exe")).toBe("League of Legends");
    expect(m("Flat")).toBeUndefined();
    expect(m("custom")).toBeUndefined();
    expect(m("counter strike 2")).toBe("Counter-Strike 2");
    expect(m("cs2")).toBeUndefined();
  });
});
