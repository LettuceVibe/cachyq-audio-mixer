/** Chapter 90 I-07: the profile menu's save box (chapter 30 §5.7). */
import { describe, expect, it } from "vitest";
import { saveBoxState } from "./profileForm";

const profiles = ["Gaming", "Podcast"];

describe("I-07 save box", () => {
  it.each(["podcast", "GAMING", "a/b", " x"])("%j disables every button", (typed) => {
    expect(saveBoxState(typed, profiles, "Gaming")).toEqual({ save: false, newFull: false, newMini: false });
  });

  it("a fresh valid name enables every button", () => {
    expect(saveBoxState("Studio", profiles, "Gaming")).toEqual({ save: true, newFull: true, newMini: true });
  });

  it("an empty box disables SAVE only", () => {
    expect(saveBoxState("", profiles, "Gaming")).toEqual({ save: false, newFull: true, newMini: true });
  });
});
