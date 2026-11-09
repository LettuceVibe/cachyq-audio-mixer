/** Summing levels by power, as the mock's bus meters do (chapter 40 §13). */

/** Levels at or below this are left out of the sum. */
const CUTOFF_DB = -85;

export function powerSum(levels: number[]): number {
  let sum = 0;
  for (const l of levels) if (l > CUTOFF_DB) sum += Math.pow(10, l / 10);
  return sum > 0 ? 10 * Math.log10(sum) : -90;
}
