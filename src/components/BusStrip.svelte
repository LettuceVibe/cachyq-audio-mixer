<script lang="ts">
  /** One bus column (chapter 50 §3.3, §3.4; chapter 10 §6): the card in the
   *  full layout, a row in Mini mode, or the kept minimised tab. */
  import { busMenuFor } from "../lib/state/actions";
  import { mixer } from "../lib/state/mixer.svelte";
  import { prefs } from "../lib/state/prefs.svelte";
  import { cssVars } from "../lib/utils/cssVars";
  import { formatGain } from "../lib/utils/fader";
  import { KNOBS, formatDb } from "../lib/utils/knob";
  import { columnKey, columnVars } from "../lib/utils/looks";
  import type { BusState, LimiterParams } from "../lib/types";
  import ColumnHeader from "./ColumnHeader.svelte";
  import Fader from "./Fader.svelte";
  import FaderStack from "./FaderStack.svelte";
  import FoldedColumn from "./FoldedColumn.svelte";
  import Knob from "./Knob.svelte";
  import Meter from "./Meter.svelte";
  import Scale from "./Scale.svelte";

  let { bus }: { bus: BusState } = $props();

  const target = $derived({ bus: bus.id });
  const folded = $derived(mixer.isFolded({ bus: bus.id }));
  const vars = $derived(columnVars(prefs.theme, columnKey("bus", bus.label)));
  const meterKey = $derived(`b:${bus.id}`);

  const copy = <T,>(v: T): T => JSON.parse(JSON.stringify(v)) as T;
  let before: LimiterParams | null = null;
  const setLimiter = (patch: Partial<LimiterParams>) => mixer.setLimiter(bus.id, { ...copy(bus.limiter), ...patch });
</script>

{#snippet limiter()}
  <Knob
    label="LIM"
    min={KNOBS.limiterThreshold.min}
    max={KNOBS.limiterThreshold.max}
    defaultValue={KNOBS.limiterThreshold.defaultValue}
    value={bus.limiter.thresholdDb}
    fmt={formatDb}
    bypassed={!bus.limiter.enabled}
    ontoggle={() => setLimiter({ enabled: !bus.limiter.enabled })}
    onchange={(v) => setLimiter({ thresholdDb: v, enabled: true })}
    onreset={(v) => setLimiter({ thresholdDb: v })}
    onturnstart={() => (before = copy(bus.limiter))}
    oncancel={() => before && mixer.setLimiter(bus.id, before)}
  />
{/snippet}

{#snippet mute(row: boolean)}
  <button class="mute" class:rowbtn={row} class:lit={bus.mute} aria-pressed={bus.mute} title="Mute" onclick={() => mixer.setMute(target, !bus.mute)}
    >M</button
  >
{/snippet}

{#if folded}
  <FoldedColumn label={bus.label} badge={bus.id} offline={!bus.online} onrestore={() => mixer.setFolded({ bus: bus.id }, false)} />
{:else if mixer.miniMode}
  <div class="strip row bus" class:offline={!bus.online} use:cssVars={vars}>
    <ColumnHeader {target} label={bus.label} badge={bus.id} part="tab" more={() => busMenuFor(bus.id)} />
    <div class="rowbody" data-faders>
      <div class="fadercol">
        <div class="titleline">
          <ColumnHeader {target} label={bus.label} part="line" />
          <!-- LIM right of the dropdown (owner request, 2026-11-12). -->
          <div class="rowlim">{@render limiter()}</div>
          {@render mute(true)}
        </div>
        <FaderStack {target} title="GAIN" gainDb={bus.gainDb} {meterKey} />
      </div>
    </div>
  </div>
{:else}
  <div class="strip card bus" class:offline={!bus.online} use:cssVars={vars}>
    <ColumnHeader {target} label={bus.label} badge={bus.id} more={() => busMenuFor(bus.id)} />
    <div class="faderarea">
      <Meter key={meterKey} />
      <Scale />
      <Fader value={bus.gainDb} onchange={(db) => mixer.setGain(target, db)} oncommit={() => mixer.endGainDrag(target)} />
    </div>
    <div class="readout">{formatGain(bus.gainDb)}</div>
    <div class="sep"></div>
    <div class="lim">{@render limiter()}</div>
    {@render mute(false)}
  </div>
{/if}

<style>
  .card {
    display: flex;
    flex-direction: column;
    gap: 10px;
    flex: 1 1 0;
    min-width: var(--bus-col-w);
    padding: 8px;
    background: linear-gradient(to top, color-mix(in srgb, var(--haze) 55%, transparent), transparent 22%), var(--bg-2);
    border: 1px solid var(--border-1);
    border-radius: 5px;
    box-shadow: inset 0 1px 0 var(--hl-top), 0 0 6px color-mix(in srgb, var(--panel-glow) 35%, transparent);
    box-shadow: inset 0 1px 0 var(--hl-top);
    container-type: inline-size;
    contain: layout style;
    position: relative;
  }
  .offline {
    opacity: 0.45;
  }
  .faderarea {
    display: flex;
    justify-content: center;
    gap: 5px;
    flex: 1 1 auto;
    padding-top: 8px;
    min-height: calc(var(--fader-h) + 8px);
  }
  .readout {
    margin-top: -2px;
    text-align: center;
    font-family: var(--mono);
    font-weight: 500;
    font-size: 11px;
    letter-spacing: 0.02em;
    color: var(--text-1);
  }
  .sep {
    flex: none;
    height: 1px;
    margin: 0 -8px;
    background: var(--border-0);
  }
  .lim {
    display: flex;
    justify-content: center;
    gap: 8px;
  }
  .mute {
    height: 22px;
    min-width: 0;
    padding: 0;
    background: var(--bg-3);
    border: 1px solid var(--border-0);
    border-radius: 2px;
    box-shadow: inset 0 1px 0 var(--hl-top);
    font-family: var(--mono);
    font-weight: 500;
    font-size: 10px;
    letter-spacing: 0.06em;
    color: var(--text-3);
  }
  .mute:hover {
    background: var(--bg-4);
    color: var(--text-2);
  }
  /* Lit-routing recipe, like every other lit button (chapter 50 §1.5, §4.8). */
  .mute.lit {
    --lit: var(--btn-mute, var(--look-lit));
    background: color-mix(in srgb, var(--lit) 14%, transparent);
    color: var(--lit);
    border-color: var(--lit);
  }
  /* The DIM control darkens every lit button (chapter 50 §6.5). */
  .mute.lit {
    filter: brightness(var(--dim-factor, 1));
  }
  /* Easy route: room that lines the bar above LIM up with the inputs'. */
  .card > .mute {
    margin-top: var(--bar-extra, 0px);
  }
  .mute.rowbtn {
    flex: none;
    width: var(--row-btn-w);
    height: var(--row-btn-h);
  }

  /* Laid out exactly like an input row (chapter 50 §3.4): row tab on top,
     row body under it, no top padding, with a selector no stronger than one
     class so the rack's first-row padding still wins. */
  .row {
    display: flex;
    flex-direction: column;
    gap: var(--btn-gap);
    flex: 1 0 auto;
    background: var(--bg-2);
    border: 1px solid var(--border-0);
    border-radius: 4px;
    box-shadow: inset 0 1px 0 var(--hl-top);
  }
  :where(.row) {
    padding: 0 8px var(--btn-gap);
  }
  .rowbody {
    display: flex;
    align-items: center;
    gap: var(--mini-gap);
    flex: 1 1 auto;
  }
  .fadercol {
    display: flex;
    flex-direction: column;
    gap: var(--btn-gap);
    flex: 1 0 auto;
    min-width: var(--mini-fader-min);
  }
  .titleline {
    display: flex;
    align-items: center;
    gap: var(--mini-gap);
  }
  /* Mini (owner request, 2026-11-12): the row's name and its dropdown may come
     together before anything shrinks. The top line rises by the name tab and
     the gap under it into the band beside the tab (its knobs and buttons lie
     right of the tab), bottom-aligned; the dropdown sits just under the tab.
     With room to spare the row centres its body as before, so the gap only
     closes, to nothing, once the window is too short for more. */
  .titleline {
    align-items: flex-end;
    margin-top: calc(-1 * (var(--row-name-tab-h) + var(--btn-gap)));
  }
  .titleline > :global(.header.inline) {
    align-self: flex-start;
    margin-top: var(--row-name-tab-h);
  }
  /* Risen over the name tab, the line's own box would take the tab's clicks
     (its minimize and reset); only what is drawn in it takes them. */
  .titleline {
    pointer-events: none;
  }
  .titleline > :global(*) {
    pointer-events: auto;
  }
  .rowlim {
    flex: none;
    display: flex;
    justify-content: center;
  }
</style>
