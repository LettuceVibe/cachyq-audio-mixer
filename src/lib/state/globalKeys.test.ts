import { beforeEach, describe, expect, it, vi } from "vitest";

const mic = { id: 1, label: "Mic", mute: false, solo: false };
const game = { id: 2, label: "Game|1", mute: false, solo: false };
const strips = [mic, game];
const easyRoute = {
  on: false,
  strips: {
    "in:Mic": { muteHold: true, soloHold: false, muteKey: "Ctrl+KeyM", soloKey: "KeyS" },
    "in:Game|1": { muteHold: false, soloHold: false, muteKey: "KeyG", soloKey: null },
  } as Record<string, { muteHold: boolean; soloHold: boolean; muteKey: string | null; soloKey: string | null }>,
};

vi.mock("./mixer.svelte", () => ({
  mixer: {
    strips,
    setMute: vi.fn((t: { strip: number }, on: boolean) => {
      strips.find((s) => s.id === t.strip)!.mute = on;
    }),
    setSolo: vi.fn((id: number, on: boolean) => {
      strips.find((s) => s.id === id)!.solo = on;
    }),
  },
}));
vi.mock("./prefs.svelte", () => ({ prefs: { easyRoute } }));

const { onGlobalKey, binding } = await import("./hotkeys");
const { parseShortcutId, shortcutId } = await import("../utils/easyRoute");
const { asStatus } = await import("../globalKeys");

describe("Easy route keys through the desktop portal", () => {
  beforeEach(() => {
    for (const s of strips) {
      s.mute = false;
      s.solo = false;
    }
    binding.active = false;
  });

  it("uses the shell's shortcut ids", () => {
    expect(shortcutId("mute", "Ctrl+KeyM", "in:Mic")).toBe("mute|Ctrl+KeyM|in:Mic");
    expect(parseShortcutId("solo|KeyN|in:Game|1")).toEqual({ control: "solo", key: "KeyN", column: "in:Game|1" });
    expect(parseShortcutId("gain|KeyN|in:Mic")).toBeNull();
    expect(parseShortcutId("mute|KeyN|bus:A1")).toBeNull();
    expect(parseShortcutId("mute|in:Mic")).toBeNull();
    expect(parseShortcutId("nothing")).toBeNull();
  });

  it("a hold control is on from the press to the release", () => {
    onGlobalKey("mute|Ctrl+KeyM|in:Mic", true);
    expect(mic.mute).toBe(true);
    onGlobalKey("mute|Ctrl+KeyM|in:Mic", false);
    expect(mic.mute).toBe(false);
  });

  it("a toggle flips on the press and ignores the release", () => {
    onGlobalKey("solo|KeyS|in:Mic", true);
    onGlobalKey("solo|KeyS|in:Mic", false);
    expect(mic.solo).toBe(true);
    onGlobalKey("solo|KeyS|in:Mic", true);
    expect(mic.solo).toBe(false);
    onGlobalKey("mute|KeyG|in:Game|1", true);
    expect(game.mute).toBe(true);
  });

  it("ignores presses while a BIND waits, and unbound controls", () => {
    binding.active = true;
    onGlobalKey("mute|KeyG|in:Game|1", true);
    expect(game.mute).toBe(false);
    binding.active = false;
    onGlobalKey("solo|KeyS|in:Game|1", true);
    onGlobalKey("mute|KeyN|in:Nobody", true);
    expect(game.solo).toBe(false);
  });

  it("ignores a shortcut left from an older key of the control", () => {
    onGlobalKey("mute|KeyQ|in:Game|1", true);
    expect(game.mute).toBe(false);
    onGlobalKey("mute|KeyG|in:Game|1", true);
    expect(game.mute).toBe(true);
  });

  it("reads the shell's status defensively", () => {
    expect(asStatus({ portal: true, bound: ["mute|Ctrl+KeyM|in:Mic", 3] })).toEqual({ portal: true, bound: ["mute|Ctrl+KeyM|in:Mic"] });
    expect(asStatus(null)).toEqual({ portal: false, bound: [] });
  });
});
