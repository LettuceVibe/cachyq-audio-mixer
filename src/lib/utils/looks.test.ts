import { describe, expect, it } from "vitest";
import { solidPalette } from "./led";
import {
  BUTTON_FIELDS,
  stripDimmed,
  KNOB_FIELDS,
  cleared,
  columnKey,
  columnVars,
  emptyLook,
  hasLook,
  hasOwn,
  inkFor,
  lookOf,
  lookVars,
  normalizeTheme,
  renameColumnLook,
  stockTheme,
  withColor,
  withPalette,
} from "./looks";

describe("column keys", () => {
  it("tell inputs and buses apart by name", () => {
    expect(columnKey("strip", "Mic")).toBe("in:Mic");
    expect(columnKey("bus", "Mic")).toBe("bus:Mic");
  });
});

describe("a column's colours", () => {
  it("follow the app-wide ones in whatever the column does not set", () => {
    let t = withColor(stockTheme(), null, "knobColor", "#112233");
    t = withColor(t, null, "buttonA", "#445566");
    t = withColor(t, "in:Mic", "knobColor", "#FF0000");
    const mic = lookOf(t, "in:Mic");
    expect(mic.knobColor).toBe("#FF0000");
    expect(mic.buttonA).toBe("#445566");
    expect(mic.buttonMute).toBeNull(); // nothing set anywhere: stock
    expect(lookOf(t, "in:Other").knobColor).toBe("#112233");
    expect(lookOf(t, null).knobColor).toBe("#112233");
    expect(hasOwn(t, "in:Mic", "knobColor")).toBe(true);
    expect(hasOwn(t, "in:Mic", "buttonA")).toBe(false);
  });

  it("use their own meter palette only when they have one", () => {
    let t = withPalette(stockTheme(), null, solidPalette("#111111"));
    expect(lookOf(t, "bus:A1").ledColors[0]).toBe("#111111");
    t = withPalette(t, "bus:A1", solidPalette("#222222"));
    expect(lookOf(t, "bus:A1").ledColors[0]).toBe("#222222");
    expect(hasOwn(t, "bus:A1", "ledColors")).toBe(true);
  });

  it("never mutate the theme, and ignore invalid colours", () => {
    const t = stockTheme();
    const next = withColor(t, "in:Mic", "buttonSolo", "#abc");
    expect(t.columns).toEqual({});
    expect(next.columns["in:Mic"]!.buttonSolo).toBe("#AABBCC");
    expect(withColor(next, "in:Mic", "buttonSolo", "nope")).toBe(next);
  });

  it("disappear once nothing of theirs is left set", () => {
    let t = withColor(stockTheme(), "in:Mic", "knobColor", "#FF0000");
    t = withColor(t, "in:Mic", "buttonB", "#00FF00");
    expect(hasLook(t, "in:Mic")).toBe(true);
    t = cleared(t, "in:Mic", KNOB_FIELDS);
    expect(t.columns["in:Mic"]!.buttonB).toBe("#00FF00");
    t = cleared(t, "in:Mic", BUTTON_FIELDS);
    expect(t.columns).toEqual({});
    expect(hasLook(t, "in:Mic")).toBe(false);
  });

  it("a reset of one tab leaves the others alone", () => {
    let t = withColor(stockTheme(), null, "knobColor", "#FF0000");
    t = withColor(t, null, "buttonMute", "#00FF00");
    t = withPalette(t, null, solidPalette("#0000FF"));
    t = cleared(t, null, BUTTON_FIELDS);
    expect(t.knobColor).toBe("#FF0000");
    expect(t.buttonMute).toBeNull();
    expect(t.ledColors).toHaveLength(75);
    t = cleared(t, null, [], true);
    expect(t.ledColors).toEqual([]);
    expect(t.knobColor).toBe("#FF0000");
  });

  it("move with a rename, or are copied when another column keeps the old name", () => {
    const t = withColor(stockTheme(), "in:Mic", "knobColor", "#FF0000");
    const moved = renameColumnLook(t, "in:Mic", "in:Voice");
    expect(Object.keys(moved.columns)).toEqual(["in:Voice"]);
    const copied = renameColumnLook(t, "in:Mic", "in:Voice", true);
    expect(Object.keys(copied.columns).sort()).toEqual(["in:Mic", "in:Voice"]);
    expect(renameColumnLook(t, "in:Nothing", "in:Else")).toBe(t);
  });
});

describe("CSS variables", () => {
  it("are set only for colours that are set, with readable text on M and S", () => {
    const vars = lookVars({ ...emptyLook(), knobColor: "#FF0000", buttonMute: "#FFFF00", buttonSolo: "#000080" });
    expect(vars).toEqual({
      "--knob-color": "#FF0000",
      "--btn-mute": "#FFFF00",
      "--btn-mute-ink": "#141414",
      "--btn-solo": "#000080",
      "--btn-solo-ink": "#FFFFFF",
    });
  });

  it("for a column carry only its own colours, so the rest is inherited", () => {
    let t = withColor(stockTheme(), null, "knobColor", "#112233");
    t = withColor(t, "bus:A1", "buttonA", "#00FF00");
    expect(columnVars(t, "bus:A1")).toEqual({ "--btn-a": "#00FF00" });
    expect(columnVars(t, "bus:B1")).toEqual({});
  });

  it("text on the stock red and amber stays dark", () => {
    expect(inkFor("#E5484D")).toBe("#141414");
    expect(inkFor("#FFB224")).toBe("#141414");
    expect(inkFor("#202020")).toBe("#FFFFFF");
  });
});

describe("normalizeTheme", () => {
  it("fills in everything an older ui.toml lacks", () => {
    const t = normalizeTheme({ knobColor: "#FF0000", knobPointer: null, ledColors: [] } as never);
    expect(t).toEqual({ ...stockTheme(), knobColor: "#FF0000" });
    expect(normalizeTheme(undefined)).toEqual(stockTheme());
    const c = normalizeTheme({ columns: { "in:Mic": { knobColor: "#00FF00" } } } as never);
    expect(c.columns["in:Mic"]).toEqual({ ...emptyLook(), knobColor: "#00FF00" });
  });
});

describe("stripDimmed", () => {
  it("dims a strip only when its chosen device is missing", () => {
    expect(stripDimmed({ online: false, kind: "hardware", hwKey: "alsa_input.usb" })).toBe(true);
    expect(stripDimmed({ online: false, kind: "hardware", hwKey: null })).toBe(false);
    expect(stripDimmed({ online: true, kind: "hardware", hwKey: "alsa_input.usb" })).toBe(false);
    expect(stripDimmed({ online: true, kind: "virtual", hwKey: null })).toBe(false);
  });
});
