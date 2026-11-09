import { describe, expect, it } from "vitest";
import { canRename, validProfileName } from "./profiles";

describe("validProfileName", () => {
  it("accepts ordinary names, spaces and non-ASCII included", () => {
    for (const ok of ["Default", "Gaming night", "Podcast 2", "Café", "a", "x".repeat(64)]) {
      expect(validProfileName(ok), ok).toBe(true);
    }
  });

  /** The same list the Rust side refuses (persist::tests), since the name is a file name. */
  it("refuses what cannot be a file name", () => {
    for (const bad of ["", "  ", " lead", "trail ", ".hidden", "a/b", "..", "x\\y", "tab\there", "bell\u0007", "del\u007f"]) {
      expect(validProfileName(bad), JSON.stringify(bad)).toBe(false);
    }
  });

  it("counts the limit in bytes, as the engine does", () => {
    expect(validProfileName("x".repeat(65))).toBe(false);
    expect(validProfileName("é".repeat(32))).toBe(true); // 64 bytes
    expect(validProfileName("é".repeat(33))).toBe(false); // 66 bytes, though only 33 characters
  });
});

describe("canRename", () => {
  const profiles = ["Default", "Gaming", "Studio"];

  it("allows a free name", () => {
    expect(canRename(profiles, "Gaming", "Streaming")).toBe(true);
  });

  it("refuses a name another profile has, whatever the case", () => {
    for (const taken of ["Studio", "studio", "STUDIO", "sTuDiO"]) {
      expect(canRename(profiles, "Gaming", taken), taken).toBe(false);
    }
  });

  it("allows keeping a profile's own name and changing only its case", () => {
    expect(canRename(profiles, "Gaming", "Gaming")).toBe(true);
    expect(canRename(profiles, "Gaming", "gaming")).toBe(true);
    expect(canRename(profiles, "Gaming", "GAMING")).toBe(true);
  });

  it("refuses an invalid name even when it is free", () => {
    expect(canRename(profiles, "Gaming", "")).toBe(false);
    expect(canRename(profiles, "Gaming", "a/b")).toBe(false);
    expect(canRename(profiles, "Gaming", ".hidden")).toBe(false);
  });
});
