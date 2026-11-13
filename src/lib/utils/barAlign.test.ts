import { describe, expect, it } from "vitest";
import { barExtras } from "./barAlign";

describe("bar alignment in Easy route", () => {
  it("gives every shorter card the difference to the tallest", () => {
    expect(barExtras([86, 94, 86, 94])).toEqual([8, 0, 8, 0]);
    expect(barExtras([103, 94])).toEqual([0, 9]);
    expect(barExtras([])).toEqual([]);
    expect(barExtras([85.6, 94])).toEqual([8.4, 0]);
  });
});
