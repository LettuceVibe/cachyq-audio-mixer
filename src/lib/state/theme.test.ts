import { describe, expect, it, vi } from "vitest";
import { LED_COUNT, solidPalette, withAlpha } from "../utils/led";
import { UNLIT_ALPHA, applyTheme, ledColors, ledDimColors, onPaletteChange, setLedPalette, setMeterColumns, stockPalette } from "./theme";
import { emptyLook, stockTheme } from "../utils/looks";

describe("the meters' palette", () => {
  it("starts as the stock blend from green to purple", () => {
    expect(ledColors()).toEqual(stockPalette());
    expect(ledDimColors()).toHaveLength(LED_COUNT);
  });

  it("shows a new palette, with every light's dim twin", () => {
    setLedPalette(solidPalette("#33CCFF"));
    expect(ledColors()[0]).toBe("#33CCFF");
    expect(ledColors()[LED_COUNT - 1]).toBe("#33CCFF");
    expect(ledDimColors()[10]).toBe(withAlpha("#33CCFF", UNLIT_ALPHA));
  });

  it("tells the meters to repaint, and stops when they leave", () => {
    const repaint = vi.fn();
    const off = onPaletteChange(repaint);
    setLedPalette(solidPalette("#FF0000"));
    expect(repaint).toHaveBeenCalledTimes(1);
    off();
    setLedPalette(solidPalette("#00FF00"));
    expect(repaint).toHaveBeenCalledTimes(1);
  });

  /** A hand-edited or damaged palette must never reach the canvases. */
  it("falls back to the stock palette for anything that is not 75 valid colours", () => {
    setLedPalette(solidPalette("#33CCFF"));
    setLedPalette(["#FF0000"]);
    expect(ledColors()).toEqual(stockPalette());
    setLedPalette(solidPalette("#33CCFF"));
    setLedPalette(null);
    expect(ledColors()).toEqual(stockPalette());
    setLedPalette(solidPalette("#33CCFF"));
    setLedPalette([...solidPalette("#33CCFF").slice(1), "not a colour"]);
    expect(ledColors()).toEqual(stockPalette());
  });

  it("applyTheme works without a document (no CSS variables to set) and still sets the lights", () => {
    expect(() => applyTheme({ ...stockTheme(), knobColor: "#FF00FF", ledColors: solidPalette("#123456") })).not.toThrow();
    expect(ledColors()[0]).toBe("#123456");
    applyTheme(stockTheme());
    expect(ledColors()).toEqual(stockPalette());
  });
});

describe("a column's own meter palette", () => {
  const theme = () => {
    const t = stockTheme();
    t.ledColors = solidPalette("#111111");
    t.columns["in:Mic"] = { ...emptyLook(), ledColors: solidPalette("#FF0000") };
    t.columns["bus:Phones"] = { ...emptyLook(), knobColor: "#00FF00" }; // no palette of its own
    return t;
  };

  it("is used by every meter of that column, the rest follow the app-wide one", () => {
    applyTheme(theme());
    setMeterColumns(new Map([["s:3", "in:Mic"], ["b:A1", "bus:Phones"], ["s:4", "in:Other"]]));
    expect(ledColors("s:3")[0]).toBe("#FF0000");
    expect(ledDimColors("s:3")[0]).toBe(withAlpha("#FF0000", UNLIT_ALPHA));
    // A mini strip's per-app meters belong to the strip's column.
    expect(ledColors("a:3:firefox")[0]).toBe("#FF0000");
    expect(ledColors("b:A1")[0]).toBe("#111111");
    expect(ledColors("s:4")[0]).toBe("#111111");
    expect(ledColors("s:99")[0]).toBe("#111111");
    expect(ledColors()[0]).toBe("#111111");
  });

  it("follows a column to its new meter, and repaints only when something changed", () => {
    applyTheme(theme());
    setMeterColumns(new Map([["s:3", "in:Mic"]]));
    const repaint = vi.fn();
    const off = onPaletteChange(repaint);
    setMeterColumns(new Map([["s:3", "in:Mic"]]));
    expect(repaint).not.toHaveBeenCalled();
    setMeterColumns(new Map([["s:5", "in:Mic"]]));
    expect(repaint).toHaveBeenCalledTimes(1);
    expect(ledColors("s:5")[0]).toBe("#FF0000");
    expect(ledColors("s:3")[0]).toBe("#111111");
    off();
    applyTheme(stockTheme());
  });
});
