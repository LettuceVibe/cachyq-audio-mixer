import { describe, expect, it } from "vitest";
import { actionsFor, keyLabel, keyName, keyResult, patchKeys, portOf } from "./easyRoute";

const key = (code: string, mods: Partial<Record<"ctrlKey" | "altKey" | "shiftKey" | "metaKey", boolean>> = {}) => ({
  code,
  ctrlKey: false,
  altKey: false,
  shiftKey: false,
  metaKey: false,
  ...mods,
});

describe("Easy route", () => {
  it("SOUND OUT takes the A buses, MIC IN the B buses", () => {
    expect(portOf("A1")).toBe("out");
    expect(portOf("A3")).toBe("out");
    expect(portOf("B2")).toBe("mic");
  });

  it("names a key by its code with the modifiers in a fixed order", () => {
    expect(keyName(key("KeyM"))).toBe("KeyM");
    expect(keyName(key("KeyM", { shiftKey: true, ctrlKey: true }))).toBe("Ctrl+Shift+KeyM");
    expect(keyName(key("F13", { metaKey: true, altKey: true }))).toBe("Alt+Super+F13");
    expect(keyName(key("ControlLeft", { ctrlKey: true }))).toBeNull();
    expect(keyName(key("ShiftRight", { shiftKey: true }))).toBeNull();
    expect(keyName(key(""))).toBeNull();
  });

  it("shows keys short", () => {
    expect(keyLabel("Ctrl+KeyM")).toBe("Ctrl+M");
    expect(keyLabel("Digit4")).toBe("4");
    expect(keyLabel("Numpad7")).toBe("Num 7");
    expect(keyLabel("Shift+ArrowUp")).toBe("Shift+Up");
    expect(keyLabel("F13")).toBe("F13");
  });

  it("finds every control bound to a key", () => {
    const strips = {
      "in:Discord": { muteHold: true, soloHold: false, muteKey: "KeyM", soloKey: "KeyS" },
      "in:Game": { muteHold: false, soloHold: false, muteKey: "KeyM", soloKey: null },
    };
    expect(actionsFor(strips, "KeyM")).toEqual([
      { column: "in:Discord", control: "mute", hold: true },
      { column: "in:Game", control: "mute", hold: false },
    ]);
    expect(actionsFor(strips, "KeyS")).toEqual([{ column: "in:Discord", control: "solo", hold: false }]);
    expect(actionsFor(strips, "Ctrl+KeyM")).toEqual([]);
  });

  it("a toggle flips on the press; a hold follows the key", () => {
    expect(keyResult(false, true, false)).toBe(true);
    expect(keyResult(false, true, true)).toBe(false);
    expect(keyResult(false, false, true)).toBeUndefined();
    expect(keyResult(true, true, false)).toBe(true);
    expect(keyResult(true, false, true)).toBe(false);
  });

  it("an entry back at stock is dropped", () => {
    expect(patchKeys(undefined, { muteHold: true })).toEqual({ muteHold: true, soloHold: false, muteKey: null, soloKey: null });
    expect(patchKeys({ muteHold: true, soloHold: false, muteKey: null, soloKey: null }, { muteHold: false })).toBeNull();
    expect(patchKeys(undefined, { soloKey: "F1" })?.soloKey).toBe("F1");
  });
});
