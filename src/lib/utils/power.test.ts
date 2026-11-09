/** Chapter 90 D-17: summing levels by power (chapter 40 §13). */
import { describe, expect, it } from "vitest";
import { powerSum } from "./power";

describe("D-17 power sum", () => {
  it("matches every vector", () => {
    const rows: Array<[number[], number]> = [
      [[-6, -6], -2.99],
      [[-6, -40], -5.998],
      [[-12], -12],
      [[-84.9], -84.9],
      [[-85, -85], -90],
      [[], -90],
      [[-90, -95], -90],
    ];
    for (const [levels, want] of rows) {
      const got = powerSum(levels);
      expect(Math.abs(got - want), `{${levels.join(", ")}} → ${got}`).toBeLessThanOrEqual(5e-4);
    }
  });
});
