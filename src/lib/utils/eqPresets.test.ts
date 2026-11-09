import { describe, expect, it } from "vitest";
import type { EqBand, EqPreset } from "../types";
import { EQ_FIRST_EXTRA, EQ_PANEL_DEFAULTS } from "./eq";
import {
  PRESET_MAX,
  PRESET_NAME_MAX,
  applyPanelBands,
  cleanName,
  findPreset,
  matchingPreset,
  panelBands,
  removePreset,
  renamePreset,
  sameBands,
  savePreset,
  suggestName,
} from "./eqPresets";

const color = (): EqBand[] => [
  { kind: "low_shelf", freqHz: 300, gainDb: 3, q: 0.7 },
  { kind: "peak", freqHz: 400, gainDb: -1.5, q: 0.8 },
  { kind: "peak", freqHz: 3000, gainDb: 6, q: 0.8 },
  { kind: "high_shelf", freqHz: 3500, gainDb: -3, q: 0.7 },
];
const panel = (): EqBand[] => EQ_PANEL_DEFAULTS.map((b) => ({ ...b }));
/** A strip's full 8-band EQ, with the panel bands tweaked and the pad set. */
const strip = (extras: EqBand[] = []): EqBand[] => [
  { ...panel()[0]!, gainDb: 4 },
  { ...panel()[1]!, gainDb: -2, freqHz: 500 },
  panel()[2]!,
  panel()[3]!,
  ...color(),
  ...extras,
];
const bell: EqBand = { kind: "peak", freqHz: 1500, gainDb: 3, q: 2 };

describe("panelBands", () => {
  it("takes the fixed four and any extras, never the color pad's", () => {
    expect(panelBands(strip())).toHaveLength(4);
    const withExtras = panelBands(strip([bell, { ...bell, freqHz: 6000 }]));
    expect(withExtras).toHaveLength(6);
    expect(withExtras[4]).toEqual(bell);
    expect(withExtras.every((b) => !color().some((c) => c.freqHz === b.freqHz && c.gainDb === b.gainDb))).toBe(true);
  });

  it("copies, so a preset never aliases live strip state", () => {
    const bands = strip();
    const saved = panelBands(bands);
    saved[0]!.gainDb = 99;
    expect(bands[0]!.gainDb).toBe(4);
  });
});

describe("applyPanelBands", () => {
  const preset: EqBand[] = [
    { kind: "low_shelf", freqHz: 80, gainDb: 5, q: 0.7 },
    { kind: "peak", freqHz: 250, gainDb: -3, q: 1.2 },
    { kind: "peak", freqHz: 3000, gainDb: 2, q: 1 },
    { kind: "high_shelf", freqHz: 9000, gainDb: 1, q: 0.7 },
    bell,
  ];

  it("replaces the panel bands and leaves the voice color alone", () => {
    const before = strip();
    const out = applyPanelBands(before, preset);
    expect(out.slice(0, 4)).toEqual(preset.slice(0, 4));
    expect(out.slice(4, EQ_FIRST_EXTRA)).toEqual(color());
    expect(out[EQ_FIRST_EXTRA]).toEqual(bell);
    expect(out).toHaveLength(EQ_FIRST_EXTRA + 1);
  });

  it("drops the strip's own extra bells when the preset has none", () => {
    const out = applyPanelBands(strip([bell, bell, bell]), preset.slice(0, 4));
    expect(out).toHaveLength(EQ_FIRST_EXTRA);
  });

  it("fills missing fixed bands from the factory ones", () => {
    const out = applyPanelBands(strip(), preset.slice(0, 2));
    expect(out[2]).toEqual(EQ_PANEL_DEFAULTS[2]);
    expect(out[3]).toEqual(EQ_PANEL_DEFAULTS[3]);
  });

  it("keeps extras in slot 8 even when an old strip has no color bands", () => {
    const old = strip().slice(0, 4);
    const out = applyPanelBands(old, preset);
    expect(out).toHaveLength(EQ_FIRST_EXTRA + 1);
    expect(out[EQ_FIRST_EXTRA]).toEqual(bell);
  });

  it("round-trips: applying what a strip saved changes nothing", () => {
    const bands = strip([bell]);
    expect(applyPanelBands(bands, panelBands(bands))).toEqual(bands);
  });

  it("does not alias the preset's band objects", () => {
    const out = applyPanelBands(strip(), preset);
    out[0]!.gainDb = -50;
    expect(preset[0]!.gainDb).toBe(5);
  });
});

describe("matching", () => {
  it("compares to the precision the panel edits in", () => {
    const a = panel();
    expect(sameBands(a, panel())).toBe(true);
    expect(sameBands(a, a.map((b) => ({ ...b, gainDb: b.gainDb + 0.04 })))).toBe(true);
    expect(sameBands(a, a.map((b) => ({ ...b, gainDb: b.gainDb + 0.2 })))).toBe(false);
    expect(sameBands(a, a.map((b) => ({ ...b, freqHz: b.freqHz + 2 })))).toBe(false);
    expect(sameBands(a, a.slice(0, 3))).toBe(false);
  });

  it("finds the preset a strip's EQ currently is, ignoring the voice color", () => {
    const saved = savePreset([], "Warm", strip())!;
    const moved = strip();
    moved[5] = { ...moved[5]!, gainDb: 9 }; // the pad moved, the panel did not
    expect(matchingPreset(saved, moved)?.name).toBe("Warm");
    moved[0] = { ...moved[0]!, gainDb: -8 };
    expect(matchingPreset(saved, moved)).toBeUndefined();
  });
});

describe("the library", () => {
  const lib = (): EqPreset[] => [
    { name: "Podcast", bands: panelBands(strip()) },
    { name: "Flat", bands: panel() },
  ];

  it("cleans names", () => {
    expect(cleanName("  Vocal \u0007boost  ")).toBe("Vocal boost");
    expect(cleanName("\u0001\u0002")).toBe("");
    expect(cleanName("é".repeat(PRESET_NAME_MAX + 5))).toHaveLength(PRESET_NAME_MAX);
  });

  it("saves a new preset at the end", () => {
    const out = savePreset(lib(), "Radio", strip([bell]))!;
    expect(out.map((p) => p.name)).toEqual(["Podcast", "Flat", "Radio"]);
    expect(out[2]!.bands).toHaveLength(5);
  });

  it("saving under an existing name updates that preset in place", () => {
    const out = savePreset(lib(), "  flat ", strip())!;
    expect(out.map((p) => p.name)).toEqual(["Podcast", "Flat"]);
    expect(out[1]!.bands[0]!.gainDb).toBe(4);
  });

  it("refuses an empty name and a full library", () => {
    expect(savePreset(lib(), "   ", strip())).toBeNull();
    const full = Array.from({ length: PRESET_MAX }, (_, i) => ({ name: `P${i}`, bands: panel() }));
    expect(savePreset(full, "One more", strip())).toBeNull();
    expect(savePreset(full, "p3", strip())).not.toBeNull(); // updating is still fine
  });

  it("renames, keeping the preset's place and curve", () => {
    const out = renamePreset(lib(), "Podcast", "Talk radio")!;
    expect(out.map((p) => p.name)).toEqual(["Talk radio", "Flat"]);
    expect(out[0]!.bands).toEqual(lib()[0]!.bands);
  });

  it("won't rename onto another preset or to nothing, but allows a case change", () => {
    expect(renamePreset(lib(), "Podcast", "flat")).toBeNull();
    expect(renamePreset(lib(), "Podcast", "  ")).toBeNull();
    expect(renamePreset(lib(), "Nope", "x")).toBeNull();
    expect(renamePreset(lib(), "Podcast", "PODCAST")!.map((p) => p.name)).toEqual(["PODCAST", "Flat"]);
  });

  it("removes by name", () => {
    expect(removePreset(lib(), "podcast").map((p) => p.name)).toEqual(["Flat"]);
    expect(removePreset(lib(), "missing")).toHaveLength(2);
  });

  it("looks names up without regard to case", () => {
    expect(findPreset(lib(), "FLAT")?.name).toBe("Flat");
    expect(findPreset(lib(), "nope")).toBeUndefined();
  });

  it("suggests the first free 'EQ n'", () => {
    expect(suggestName([])).toBe("EQ 1");
    expect(suggestName([{ name: "EQ 1", bands: [] }, { name: "eq 3", bands: [] }])).toBe("EQ 2");
  });

  it("never mutates the library it is given", () => {
    const before = lib();
    const snapshot = JSON.stringify(before);
    savePreset(before, "New", strip());
    savePreset(before, "Flat", strip());
    renamePreset(before, "Flat", "Other");
    removePreset(before, "Flat");
    expect(JSON.stringify(before)).toBe(snapshot);
  });
});
