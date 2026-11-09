<script lang="ts">
  /** A gain fader (chapter 50 §4.4, §4.5, §5.1–§5.5): vertical beside a
   *  column's meter, or horizontal with an optional meter as its track. A
   *  press jumps to the pointer, then the drag is relative; values go out
   *  through `onchange` while moving and `oncommit` when a change is done. */
  import { openMenu } from "../lib/state/ui.svelte";
  import { Detent } from "../lib/utils/detent";
  import {
    FADER_MIN_DB,
    UNITY_POS,
    dbFromPos,
    isSilent,
    keyStepDb,
    posFromDb,
    trackPressPos,
    wheelStepDb,
    type FaderKey,
  } from "../lib/utils/fader";
  import { clamp, roundTo } from "../lib/utils/round";
  import Meter from "./Meter.svelte";

  interface Props {
    /** Gain in dB; −∞ is silence. */
    value: number;
    horizontal?: boolean;
    /** Accessible label: "Gain" or "<app> volume". */
    label?: string;
    /** Draw this meter as the track (horizontal faders only). */
    meterKey?: string;
    onchange: (db: number) => void;
    oncommit: () => void;
  }
  let { value, horizontal = false, label = "Gain", meterKey, onchange, oncommit }: Props = $props();

  let el = $state<HTMLDivElement>();
  let dragging = $state(false);
  let pos = 0;
  let last = 0;
  /** Screen px covering the whole range, measured at the press. */
  let travel = 1;
  let startValue = 0;
  const detent = new Detent(UNITY_POS);

  const shown = $derived(Number.isFinite(value) ? clamp(posFromDb(value), 0, 1) : 0);
  const ariaValue = $derived(isSilent(value) ? FADER_MIN_DB : roundTo(value, 0.1));
  const KEYS = new Set<string>(["ArrowUp", "ArrowDown", "PageUp", "PageDown", "Home", "End"]);

  const dbAt = (p: number) => (p <= 0 ? -Infinity : p === UNITY_POS ? 0 : dbFromPos(p));
  const coord = (e: MouseEvent) => (horizontal ? e.clientX : e.clientY);

  function once(db: number) {
    onchange(db);
    oncommit();
  }

  function onpointerdown(e: PointerEvent) {
    if (e.button !== 0 || !el) return;
    e.preventDefault();
    el.focus({ preventScroll: true });
    el.setPointerCapture?.(e.pointerId);
    const r = el.getBoundingClientRect();
    travel = Math.max(1, horizontal ? r.width : r.height);
    const offset = horizontal ? e.clientX - r.left : e.clientY - r.top;
    startValue = value;
    pos = trackPressPos(offset, travel, horizontal);
    last = coord(e);
    detent.begin(pos, UNITY_POS);
    dragging = true;
    onchange(dbAt(pos));
  }

  function onpointermove(e: PointerEvent) {
    if (!dragging) return;
    const now = coord(e);
    const d = horizontal ? now - last : last - now;
    last = now;
    if (d === 0) return;
    const per = (e.shiftKey ? 0.1 : 1) / travel;
    pos = clamp(detent.step(pos, d, per), 0, 1);
    onchange(dbAt(pos));
  }

  function end() {
    if (!dragging) return;
    dragging = false;
    oncommit();
  }

  function onpointerup(e: PointerEvent) {
    if (el?.hasPointerCapture?.(e.pointerId)) el.releasePointerCapture(e.pointerId);
    end();
  }

  /** Escape during a drag puts back the value it started from. */
  function onWindowKeydown(e: KeyboardEvent) {
    if (!dragging || e.key !== "Escape") return;
    e.stopImmediatePropagation();
    e.stopPropagation();
    e.preventDefault();
    onchange(startValue);
    end();
  }

  function onkeydown(e: KeyboardEvent) {
    const k = e.key;
    if (!KEYS.has(k) && !(horizontal && (k === "ArrowLeft" || k === "ArrowRight"))) return;
    e.preventDefault();
    once(keyStepDb(value, k as FaderKey, e.shiftKey));
  }

  // The page must not scroll under the wheel: a non-passive listener.
  $effect(() => {
    const node = el;
    if (!node) return;
    const wheel = (e: WheelEvent) => {
      e.preventDefault();
      const d = e.deltaY !== 0 ? -e.deltaY : e.deltaX;
      if (d === 0) return;
      once(wheelStepDb(value, d > 0 ? 1 : -1, e.shiftKey));
    };
    node.addEventListener("wheel", wheel, { passive: false });
    return () => node.removeEventListener("wheel", wheel);
  });

  function oncontextmenu(e: MouseEvent) {
    openMenu(e, [{ label: "Reset to 0.0 dB", action: () => once(0) }], label.toUpperCase());
  }
</script>

<svelte:window onkeydowncapture={onWindowKeydown} />

<div
  bind:this={el}
  class="fader"
  class:horizontal
  class:dragging
  role="slider"
  tabindex="0"
  aria-label={label}
  aria-orientation={horizontal ? "horizontal" : "vertical"}
  aria-valuemin={FADER_MIN_DB}
  aria-valuemax={12}
  aria-valuenow={ariaValue}
  {onpointerdown}
  {onpointermove}
  {onpointerup}
  onpointercancel={onpointerup}
  ondblclick={() => once(0)}
  {onkeydown}
  {oncontextmenu}
>
  {#if horizontal && meterKey}
    <div class="metertrack"><Meter key={meterKey} horizontal /></div>
  {:else}
    <div class="track"></div>
  {/if}
  {#if horizontal}
    <div class="unity" style:left="{UNITY_POS * 100}%"></div>
    <div class="handle" style:left="{shown * 100}%"></div>
  {:else}
    <div class="handle" style:top="{(1 - shown) * 100}%"></div>
  {/if}
</div>

<style>
  .fader {
    position: relative;
    flex: none;
    width: 34px;
    height: 100%;
    min-height: var(--fader-h);
    cursor: pointer;
    touch-action: none;
  }
  .track {
    position: absolute;
    left: 50%;
    top: 0;
    bottom: 0;
    width: 4px;
    margin-left: -2px;
    background: var(--bg-0);
    border-radius: 2px;
    box-shadow: var(--track-shadow);
  }
  .handle {
    position: absolute;
    left: 0;
    width: 34px;
    height: 14px;
    transform: translateY(-50%);
    background: var(--bg-3);
    border: 1px solid var(--border-1);
    border-radius: 2px;
    box-shadow:
      inset 0 1px 0 var(--hl-top),
      0 1px 2px rgba(0, 0, 0, 0.4);
    pointer-events: none;
  }
  .handle::after {
    content: "";
    position: absolute;
    left: 4px;
    right: 4px;
    top: 50%;
    height: 2px;
    margin-top: -1px;
    border-radius: 1px;
    background: var(--text-1);
  }
  .fader:hover .handle {
    background: var(--bg-4);
  }
  .fader.dragging .handle {
    border-color: var(--accent);
  }

  .fader.horizontal {
    width: 100%;
    height: 16px;
    min-height: 0;
  }
  .horizontal .track {
    left: 0;
    right: 0;
    top: 50%;
    bottom: auto;
    width: auto;
    height: 4px;
    margin: -2px 0 0;
  }
  .metertrack {
    position: absolute;
    left: 0;
    right: 0;
    top: 50%;
    height: 7px;
    margin-top: -3.5px;
    border-radius: 1px;
    overflow: hidden;
  }
  .unity {
    position: absolute;
    top: 2px;
    bottom: 2px;
    width: 1px;
    background: var(--border-1);
    pointer-events: none;
  }
  .horizontal .handle {
    top: 0;
    width: 10px;
    height: 16px;
    transform: translateX(-50%);
  }
  .horizontal .handle::after {
    left: 50%;
    right: auto;
    top: 3px;
    bottom: 3px;
    width: 2px;
    height: auto;
    margin: 0 0 0 -1px;
  }
</style>
