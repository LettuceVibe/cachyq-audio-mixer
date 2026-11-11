<script lang="ts">
  /** One input column (chapter 50 §3.2, §3.4; chapter 10 §5): a card in the
   *  full layout, a row in Mini mode, or the kept minimised tab. Its single
   *  root element is the column the rack reorders. */
  import { addStripItems, busAddMenuItems, busMenuFor } from "../lib/state/actions";
  import { mixer } from "../lib/state/mixer.svelte";
  import { prefs } from "../lib/state/prefs.svelte";
  import { openMenu } from "../lib/state/ui.svelte";
  import { busRows, kindOf, pairOf, byBusOrder } from "../lib/utils/buses";
  import { cssVars } from "../lib/utils/cssVars";
  import { formatGain } from "../lib/utils/fader";
  import { columnKey, columnVars } from "../lib/utils/looks";
  import { REMOVE_CONFIRM, joinGroups } from "../lib/utils/menus";
  import type { BusId, StripState } from "../lib/types";
  import ColumnHeader from "./ColumnHeader.svelte";
  import Fader from "./Fader.svelte";
  import FaderStack from "./FaderStack.svelte";
  import FoldedColumn from "./FoldedColumn.svelte";
  import KnobRow from "./KnobRow.svelte";
  import Meter from "./Meter.svelte";
  import Scale from "./Scale.svelte";

  let { strip }: { strip: StripState } = $props();

  const target = $derived({ strip: strip.id });
  const folded = $derived(mixer.isFolded({ strip: strip.id }));
  const vars = $derived(columnVars(prefs.theme, columnKey("strip", strip.label)));
  const meterKey = $derived(`s:${strip.id}`);
  const busIds = $derived(mixer.buses.map((b) => b.id));
  const rows = $derived(busRows(busIds));
  /** Mini rows: one line in pair order, A1 B1 A2 B2 … */
  const pairOrder = $derived(
    [...busIds].sort((a, b) => pairOf(a) - pairOf(b) || (kindOf(a) === "A" ? -1 : 1) || byBusOrder(a, b)),
  );

  const nameMenu = () =>
    joinGroups(addStripItems(), [
      { label: "Remove strip", danger: true, confirm: REMOVE_CONFIRM, action: () => void mixer.removeStrip(strip.id) },
    ]);

  const routed = (b: BusId) => !!strip.routes[b];
  function routeMenu(e: MouseEvent, b: BusId) {
    openMenu(e, busMenuFor(b), "Buses");
  }
  function gridMenu(e: MouseEvent) {
    if (e.defaultPrevented || e.target !== e.currentTarget) return;
    openMenu(e, busAddMenuItems(), "Buses");
  }
</script>

{#snippet route(b: BusId)}
  <button
    class="route"
    class:b={kindOf(b) === "B"}
    class:lit={routed(b)}
    aria-pressed={routed(b)}
    title="Send to {b}"
    onclick={() => mixer.setRoute(strip.id, b, !routed(b))}
    oncontextmenu={(e) => routeMenu(e, b)}>{b}</button
  >
{/snippet}

{#snippet muteSolo()}
  <button class="mute" class:lit={strip.mute} aria-pressed={strip.mute} title="Mute" onclick={() => mixer.setMute(target, !strip.mute)}
    >M</button
  >
  <button class="solo" class:lit={strip.solo} aria-pressed={strip.solo} title="Solo" onclick={() => mixer.setSolo(strip.id, !strip.solo)}
    >S</button
  >
{/snippet}

{#if folded}
  <FoldedColumn label={strip.label} offline={!strip.online} onrestore={() => mixer.setFolded({ strip: strip.id }, false)} />
{:else if mixer.miniMode}
  <div class="strip row input" class:offline={!strip.online} use:cssVars={vars}>
    <ColumnHeader {target} label={strip.label} part="tab" onreset={() => void mixer.resetStrip(strip.id)} more={nameMenu} />
    <div class="rowbody" data-faders>
      <div class="fadercol">
        <div class="titleline">
          <ColumnHeader {target} label={strip.label} part="line" />
          <div class="rowbtns">
            {#each pairOrder as b (b)}{@render route(b)}{/each}
            {@render muteSolo()}
          </div>
        </div>
        <FaderStack {target} title={strip.mini ? "MAIN" : "GAIN"} gainDb={strip.gainDb} {meterKey} apps={strip.mini} />
      </div>
      <div class="knobcol"><KnobRow {strip} mini /></div>
    </div>
  </div>
{:else}
  <div class="strip card input" class:offline={!strip.online} use:cssVars={vars}>
    <ColumnHeader {target} label={strip.label} onreset={() => void mixer.resetStrip(strip.id)} more={nameMenu} />
    {#if strip.mini}
      <div class="ministack"><FaderStack {target} title="MAIN" gainDb={strip.gainDb} {meterKey} apps /></div>
    {:else}
      <div class="faderarea">
        <Meter key={meterKey} />
        <Scale />
        <Fader value={strip.gainDb} onchange={(db) => mixer.setGain(target, db)} oncommit={() => mixer.endGainDrag(target)} />
      </div>
      <div class="readout">{formatGain(strip.gainDb)}</div>
    {/if}
    <div class="sep"></div>
    <div class="knobs"><KnobRow {strip} /></div>
    <div class="sep"></div>
    <div class="routing" oncontextmenu={gridMenu} role="group" aria-label="Routing">
      {#each rows as r (r.n)}
        <div class="pairrow" class:single={!r.a || !r.b}>
          {#if r.a}{@render route(r.a)}{/if}
          {#if r.b}{@render route(r.b)}{/if}
        </div>
      {/each}
    </div>
    <div class="ms">{@render muteSolo()}</div>
  </div>
{/if}

<style>
  .card {
    display: flex;
    flex-direction: column;
    gap: 10px;
    flex: 1 1 0;
    min-width: var(--input-col-w);
    padding: 8px;
    background: linear-gradient(to top, color-mix(in srgb, var(--haze) 55%, transparent), transparent 22%), var(--bg-2);
    border: 1px solid var(--border-1);
    border-radius: 5px;
    box-shadow: inset 0 1px 0 var(--hl-top), 0 0 6px color-mix(in srgb, var(--panel-glow) 35%, transparent);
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
  .ministack {
    flex: 1 1 auto;
    min-height: 0;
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
  /* The lower block: one evenly spaced grid whose margin to the card edge
     equals its inner gaps (chapter 50 §3.2). */
  .knobs {
    margin: -6px -8px;
  }
  .routing {
    display: flex;
    flex-direction: column;
    gap: var(--btn-gap);
    margin: -6px calc(var(--btn-gap) - 8px) 0;
  }
  .pairrow {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--btn-gap);
  }
  .pairrow.single {
    grid-template-columns: calc(50% - var(--btn-gap) / 2);
    justify-content: center;
  }
  .ms {
    display: flex;
    gap: var(--btn-gap);
    margin: -6px calc(var(--btn-gap) - 8px) calc(var(--btn-gap) - 8px);
  }
  .ms button {
    flex: 1 1 0;
  }

  /* Plates for routing, M and S (chapter 50 §4.8). */
  .route,
  .mute,
  .solo {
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
    overflow: hidden;
  }
  .route:hover,
  .mute:hover,
  .solo:hover {
    background: var(--bg-4);
    color: var(--text-2);
  }
  .route.lit {
    --lit: var(--btn-a, var(--look-lit));
    background: color-mix(in srgb, var(--lit) 14%, transparent);
    color: var(--lit);
    border-color: var(--lit);
  }
  .route.b.lit {
    --lit: var(--btn-b, var(--look-lit));
  }
  /* M and S light like A and B: the lit-routing recipe, no ink (chapter 50 §1.5, §4.8). */
  .mute.lit,
  .solo.lit {
    background: color-mix(in srgb, var(--lit) 14%, transparent);
    color: var(--lit);
    border-color: var(--lit);
  }
  .mute.lit {
    --lit: var(--btn-mute, var(--look-lit));
  }
  .solo.lit {
    --lit: var(--btn-solo, var(--look-lit));
  }
  /* The DIM control darkens every lit button (chapter 50 §6.5). */
  .route.lit,
  .mute.lit,
  .solo.lit {
    filter: brightness(var(--dim-factor, 1));
  }

  /* Mini rows (chapter 50 §3.4): the row tab on top, the row body under it.
     No top padding, so the tab hangs from the card's edge; set with a selector
     no stronger than one class, so the rack's padding on a group's first row
     still wins (chapter 60 §6.1). */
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
  .rowbtns {
    display: flex;
    gap: var(--btn-gap);
    flex-wrap: nowrap;
  }
  .rowbtns button {
    width: var(--row-btn-w);
    height: var(--row-btn-h);
    flex: none;
  }
  .knobcol {
    flex: none;
    width: var(--mini-knobs-w);
    display: flex;
    flex-direction: column;
    gap: var(--btn-gap);
  }
</style>
