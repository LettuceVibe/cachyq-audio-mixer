/** Rounding to a step, halves toward +∞, never returning −0 (chapter 40's
 *  r₁, r₀.₅ and so on). */

/** Rounds `v` to a multiple of `step` (> 0). A tiny allowance absorbs the
 *  binary error of values like 0.15 × 10 = 1.4999999999999998, so that
 *  written halves really do round up. */
export function roundTo(v: number, step: number): number {
  if (!Number.isFinite(v)) return v;
  const inv = 1 / step;
  // Steps of 0.1, 0.01 … divide exactly by their inverse; others multiply.
  const whole = Number.isInteger(Math.round(inv * 1e9) / 1e9) && inv >= 1;
  const k = Math.floor((whole ? v * Math.round(inv) : v / step) + 0.5 + 1e-9);
  const out = whole ? k / Math.round(inv) : k * step;
  return out === 0 ? 0 : out;
}

export function clamp(v: number, lo: number, hi: number): number {
  return Math.min(hi, Math.max(lo, v));
}
