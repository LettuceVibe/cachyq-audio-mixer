<script lang="ts">
  /** The voice-colour panel (chapter 50 §4.14; chapter 10 §9.2): a pad whose
   *  dot drives the four reserved EQ bands. Moving the dot switches the EQ
   *  on; the panel's ON/OFF is the EQ's own switch. */
  import { mixer } from "../lib/state/mixer.svelte";
  import { openMenu, ui } from "../lib/state/ui.svelte";
  import { snapPx } from "../lib/utils/detent";
  import { clamp } from "../lib/utils/round";
  import { colorReadout, isNeutralColor, voiceColorXY, withVoiceColor } from "../lib/utils/voiceColor";
  import Panel from "./Panel.svelte";

  let { strip: id }: { strip: number } = $props();

  const strip = $derived(mixer.strip(id));
  const close = () => (ui.colorStrip = null);
  const copy = <T,>(v: T): T => JSON.parse(JSON.stringify(v)) as T;

  const xy = $derived(strip ? voiceColorXY(strip.eq.bands) : { x: 0, y: 0 });
  const neutral = $derived(isNeutralColor(xy.x, xy.y));
  const readout = $derived(colorReadout(xy.x, xy.y));
  const signed = (v: number) => `${v > 0 ? "+" : ""}${v.toFixed(1)} dB`;

  function place(x: number, y: number, enable: boolean) {
    if (!strip) return;
    const eq = copy(strip.eq);
    mixer.setEq(id, { enabled: enable ? true : eq.enabled, bands: withVoiceColor(eq.bands, x, y) });
  }

  let pad = $state<HTMLDivElement>();
  let dragging = $state(false);
  let over = $state(false);

  function at(e: PointerEvent) {
    const r = pad!.getBoundingClientRect();
    let x = 2 * ((e.clientX - r.left) / r.width) - 1;
    let y = 1 - 2 * ((e.clientY - r.top) / r.height);
    // Each axis snaps to its centre line within 4 screen px.
    if (snapPx(e.clientX, r.left + r.width / 2)) x = 0;
    if (snapPx(e.clientY, r.top + r.height / 2)) y = 0;
    place(clamp(x, -1, 1), clamp(y, -1, 1), true);
  }

  function onpointerdown(e: PointerEvent) {
    if (e.button !== 0 || !pad) return;
    e.preventDefault();
    pad.setPointerCapture?.(e.pointerId);
    dragging = true;
    at(e);
  }
  function onpointermove(e: PointerEvent) {
    if (dragging) at(e);
  }
  function onpointerup(e: PointerEvent) {
    if (pad?.hasPointerCapture?.(e.pointerId)) pad.releasePointerCapture(e.pointerId);
    dragging = false;
  }
</script>

{#snippet plates()}
  {#if strip}
    <button class="plate" disabled={neutral} onclick={() => place(0, 0, false)}>RESET</button>
    <button
      class="plate"
      class:on={strip.eq.enabled}
      aria-pressed={strip.eq.enabled}
      onclick={() => strip && mixer.setEq(id, { ...copy(strip.eq), enabled: !strip.eq.enabled })}>{strip.eq.enabled ? "ON" : "OFF"}</button
    >
  {/if}
{/snippet}

{#if strip}
  <Panel title="COLOR" name={strip.label} width={420} onclose={close} {plates}>
    <div
      bind:this={pad}
      class="pad"
      role="slider"
      tabindex="-1"
      aria-label="Voice colour"
      aria-valuetext="tone {signed(readout.tiltDb)}, presence {signed(readout.presenceDb)}"
      aria-valuenow={xy.x}
      {onpointerdown}
      {onpointermove}
      {onpointerup}
      onpointercancel={onpointerup}
      onpointerenter={() => (over = true)}
      onpointerleave={() => (over = false)}
      ondblclick={() => place(0, 0, false)}
      oncontextmenu={(e) => openMenu(e, [{ label: "Reset to neutral", action: () => place(0, 0, false) }], "COLOR")}
    >
      <i class="q v" style:left="25%"></i><i class="q v" style:left="75%"></i>
      <i class="q h" style:top="25%"></i><i class="q h" style:top="75%"></i>
      <i class="axis v" style:left="50%"></i><i class="axis h" style:top="50%"></i>
      <span class="edge dark">DARK</span><span class="edge bright">BRIGHT</span>
      <span class="edge present">PRESENT</span><span class="edge soft">SOFT</span>
      <div
        class="dot"
        class:off={!neutral}
        class:hot={over || dragging}
        style:left="{((xy.x + 1) / 2) * 100}%"
        style:top="{((1 - xy.y) / 2) * 100}%"
      ></div>
    </div>
    <div class="readout">
      <span>TONE <b class:lit={readout.tiltDb !== 0}>{signed(readout.tiltDb)}</b></span>
      <span>PRESENCE <b class:lit={readout.presenceDb !== 0}>{signed(readout.presenceDb)}</b></span>
    </div>
    <div class="hint">Drag the dot to shape the voice · double-click or right-click to centre it</div>
  </Panel>
{/if}

<style>
  .pad {
    position: relative;
    width: 100%;
    aspect-ratio: 3 / 2;
    background: var(--bg-0);
    border: 1px solid var(--border-0);
    border-radius: 2px;
    box-shadow: var(--track-shadow);
    cursor: crosshair;
    touch-action: none;
    overflow: hidden;
  }
  i {
    position: absolute;
    pointer-events: none;
  }
  .v {
    top: 0;
    bottom: 0;
    width: 1px;
  }
  .h {
    left: 0;
    right: 0;
    height: 1px;
  }
  .q {
    background: rgba(255, 255, 255, 0.04);
  }
  .axis {
    background: rgba(255, 255, 255, 0.1);
  }
  .edge {
    position: absolute;
    pointer-events: none;
    font-family: var(--mono);
    font-weight: 500;
    font-size: 9px;
    letter-spacing: 0.1em;
    color: var(--text-3);
  }
  .dark {
    left: 8px;
    top: 50%;
    transform: translateY(-50%);
  }
  .bright {
    right: 8px;
    top: 50%;
    transform: translateY(-50%);
  }
  .present {
    top: 6px;
    left: 50%;
    transform: translateX(-50%);
  }
  .soft {
    bottom: 6px;
    left: 50%;
    transform: translateX(-50%);
  }
  .dot {
    position: absolute;
    width: 14px;
    height: 14px;
    margin: -7px 0 0 -7px;
    border-radius: 50%;
    background: var(--bg-3);
    border: 2px solid var(--text-3);
    pointer-events: none;
  }
  .dot.off {
    border-color: var(--accent);
    box-shadow: 0 0 8px var(--accent-glow);
  }
  .dot.hot {
    border-color: var(--accent-hot);
  }
  .readout {
    display: flex;
    justify-content: space-between;
    font-family: var(--mono);
    font-weight: 500;
    font-size: 9px;
    letter-spacing: 0.08em;
    color: var(--text-3);
  }
  b {
    margin-left: 4px;
    font-weight: 500;
    font-size: 10px;
    letter-spacing: 0;
    color: var(--text-2);
  }
  b.lit {
    color: var(--accent);
  }
  .hint {
    text-align: center;
    font-size: 10px;
    color: var(--text-3);
  }
</style>
