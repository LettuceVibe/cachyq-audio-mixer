<script lang="ts">
  /** An input column's processing row (chapter 50 §4.10; chapter 10 §5.6):
   *  COLOR · GATE · COMP · EQ/DYN, sized in a unit that follows the column's
   *  width (fixed at 1 px in Mini rows). */
  import { mixer } from "../lib/state/mixer.svelte";
  import { ui } from "../lib/state/ui.svelte";
  import { KNOBS } from "../lib/utils/knob";
  import { isNeutralColor, voiceColorXY } from "../lib/utils/voiceColor";
  import type { CompParams, GateParams, StripState } from "../lib/types";
  import Knob from "./Knob.svelte";

  let { strip, mini = false }: { strip: StripState; mini?: boolean } = $props();

  /** "-40.0dB": one decimal, no space, so it stays inside its column. */
  const rowDb = (v: number) => `${v.toFixed(1)}dB`;
  const copy = <T,>(v: T): T => JSON.parse(JSON.stringify(v)) as T;

  const colorOn = $derived.by(() => {
    const { x, y } = voiceColorXY(strip.eq.bands);
    return strip.eq.enabled && !isNeutralColor(x, y);
  });

  // Each knob keeps the record from the start of a turn, so Escape can put
  // the processor back exactly (on/off included).
  let gateBefore: GateParams | null = null;
  let compBefore: CompParams | null = null;

  const setGate = (patch: Partial<GateParams>) => mixer.setGate(strip.id, { ...copy(strip.gate), ...patch });
  const setComp = (patch: Partial<CompParams>) => mixer.setComp(strip.id, { ...copy(strip.comp), ...patch });
</script>

<div class="knobrow" class:mini>
  <button
    class="colortab plate"
    class:on={colorOn}
    aria-pressed={colorOn}
    title="Voice colour"
    onclick={() => (ui.colorStrip = strip.id)}><span>COLOR</span></button
  >
  <Knob
    small
    label="GATE"
    min={KNOBS.gateThreshold.min}
    max={KNOBS.gateThreshold.max}
    defaultValue={KNOBS.gateThreshold.defaultValue}
    value={strip.gate.thresholdDb}
    fmt={rowDb}
    bypassed={!strip.gate.enabled}
    ontoggle={() => setGate({ enabled: !strip.gate.enabled })}
    onchange={(v) => setGate({ thresholdDb: v, enabled: true })}
    onreset={(v) => setGate({ thresholdDb: v })}
    onturnstart={() => (gateBefore = copy(strip.gate))}
    oncancel={() => gateBefore && mixer.setGate(strip.id, gateBefore)}
  />
  <Knob
    small
    label="COMP"
    min={KNOBS.compThreshold.min}
    max={KNOBS.compThreshold.max}
    defaultValue={KNOBS.compThreshold.defaultValue}
    value={strip.comp.thresholdDb}
    fmt={rowDb}
    bypassed={!strip.comp.enabled}
    ontoggle={() => setComp({ enabled: !strip.comp.enabled })}
    onchange={(v) => setComp({ thresholdDb: v, enabled: true })}
    onreset={(v) => setComp({ thresholdDb: v })}
    onturnstart={() => (compBefore = copy(strip.comp))}
    oncancel={() => compBefore && mixer.setComp(strip.id, compBefore)}
  />
  <div class="pair">
    <button class="plate eq" class:on={strip.eq.enabled} aria-pressed={strip.eq.enabled} onclick={() => (ui.eqStrip = strip.id)}
      >EQ</button
    >
    <button
      class="plate dyn"
      class:on={strip.gate.enabled || strip.comp.enabled}
      aria-pressed={strip.gate.enabled || strip.comp.enabled}
      onclick={() => (ui.dynStrip = strip.id)}>DYN</button
    >
  </div>
</div>

<style>
  .knobrow {
    --u: min(calc(100cqi / 110), 1.3px);
    display: grid;
    grid-template-columns: calc(13 * var(--u)) calc(27 * var(--u)) calc(27 * var(--u)) calc(32 * var(--u));
    justify-content: space-evenly;
    align-items: center;
    justify-items: center;
  }
  .knobrow.mini {
    --u: 1px;
  }
  .colortab {
    width: calc(13 * var(--u));
    height: calc(44 * var(--u));
    padding: 0;
    font-size: 8.5px;
    letter-spacing: 0.08em;
    line-height: 1;
  }
  .colortab span {
    writing-mode: vertical-rl;
    transform: rotate(180deg);
  }
  .pair {
    display: flex;
    flex-direction: column;
    gap: calc(2 * var(--u));
  }
  .pair .plate {
    width: calc(32 * var(--u));
    height: calc(21 * var(--u));
    padding: 0;
    font-size: 10px;
  }
  /* Lit COLOR, EQ and DYN: the lit-routing recipe (chapter 50 §1.5, §4.10)
     with a colour of their own, each falling back to the stock look. */
  .colortab.on,
  .plate.eq.on,
  .plate.dyn.on {
    background: color-mix(in srgb, var(--lit) 14%, transparent);
    color: var(--lit);
    border-color: var(--lit);
  }
  .colortab.on {
    --lit: var(--btn-color, var(--look-lit));
  }
  .plate.eq.on {
    --lit: var(--btn-eq, var(--look-lit));
  }
  .plate.dyn.on {
    --lit: var(--btn-dyn, var(--look-lit));
  }
  /* The DIM control darkens every lit button (chapter 50 §6.5). */
  .colortab.on,
  .plate.eq.on,
  .plate.dyn.on {
    filter: brightness(var(--dim-factor, 1));
  }
  .plate:hover:not(.on) {
    background: var(--bg-4);
    color: var(--text-2);
  }
</style>
