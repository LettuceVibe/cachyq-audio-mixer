<script lang="ts">
  /** A rotary control (chapter 50 §4.7, §5.1, §5.4). A turn follows mouse
   *  movement with the pointer locked where possible, reading mouse events on
   *  the document only; Escape during a turn cancels just the turn. The
   *  colours panel renders it with the first seven props only. */
  import { openMenu } from "../lib/state/ui.svelte";
  import { Detent, stepTo } from "../lib/utils/detent";
  import { knobAngle, knobT, knobValue, type KnobSpec } from "../lib/utils/knob";
  import { IS_WINDOWS, clipCursor, noteCursor, restoreCursor } from "../lib/utils/cursorHold";
  import { holdPointer, type PointerHold } from "../lib/utils/pointerHold";
  import { clamp, roundTo } from "../lib/utils/round";
  import { screenScale } from "../lib/utils/screen";
  import { dragDelta } from "../lib/utils/vdrag";

  interface Props {
    label: string;
    min: number;
    max: number;
    value: number;
    defaultValue: number;
    fmt?: (v: number) => string;
    onchange: (v: number) => void;
    taper?: "linear" | "log";
    /** Stored rounding step (0: none). */
    step?: number;
    /** The knob row's reduced size (chapter 50 §4.10). */
    small?: boolean;
    /** The processor is bypassed: the value arc is grey. */
    bypassed?: boolean;
    /** Makes the label a switch for the processor. */
    ontoggle?: () => void;
    /** The right-click reset (defaults to `onchange`). */
    onreset?: (v: number) => void;
    /** A turn begins / is cancelled (defaults: nothing / back to the start value). */
    onturnstart?: () => void;
    oncancel?: () => void;
  }
  let {
    label,
    min,
    max,
    value,
    defaultValue,
    fmt,
    onchange,
    taper = "linear",
    step = 0,
    small = false,
    bypassed = false,
    ontoggle,
    onreset,
    onturnstart,
    oncancel,
  }: Props = $props();

  /** Knob travel for the whole range, in layout px. */
  const TRAVEL_PX = 150;

  const spec = $derived<KnobSpec>({ min, max, taper, step, defaultValue });
  const t = $derived(clamp(knobT(spec, clamp(value, min, max)), 0, 1));
  const tDefault = $derived(clamp(knobT(spec, defaultValue), 0, 1));
  const text = (v: number) => (fmt ? fmt(v) : String(roundTo(v, 0.1)));

  let el = $state<HTMLDivElement>();
  let hover = $state(false);
  let turning = $state(false);

  // ---- the dial --------------------------------------------------------------

  const C = 14;
  const point = (deg: number, r: number) => {
    const a = (deg * Math.PI) / 180;
    return `${(C + r * Math.sin(a)).toFixed(3)} ${(C - r * Math.cos(a)).toFixed(3)}`;
  };
  function arc(from: number, to: number, r = 12): string {
    const large = to - from > 180 ? 1 : 0;
    return `M ${point(from, r)} A ${r} ${r} 0 ${large} 1 ${point(to, r)}`;
  }
  const angle = $derived(knobAngle(t));

  // ---- turning -----------------------------------------------------------------

  let pos = 0;
  let start = 0;
  let last = 0;
  let scale = 1;
  let hold: PointerHold | null = null;
  const detent = new Detent(0);

  const valueAt = (p: number) => {
    const v = clamp(knobValue(spec, p), min, max);
    return step > 0 ? roundTo(v, step) : v;
  };

  function onpointerdown(e: PointerEvent) {
    if (e.button !== 0 || !el || turning) return;
    // Do not cancel the pointer press: that would also suppress the mouse
    // events of this press (mousemove while held, mouseup), which are all the
    // turn listens to (§5.4), so the knob would only move after release.
    // The mouse press is cancelled instead (onmousedown), which stops text
    // selection and dragging without suppressing anything.
    el.focus({ preventScroll: true });
    start = value;
    pos = t;
    last = e.clientY;
    scale = screenScale(el, false);
    detent.begin(pos, tDefault);
    turning = true;
    onturnstart?.();
    noteCursor();
    hold = holdPointer(el, cancel, (raw) => raw && turning && clipCursor(), IS_WINDOWS);
    document.addEventListener("mousemove", onmousemove);
    document.addEventListener("mouseup", finish);
    document.addEventListener("visibilitychange", onHidden);
    window.addEventListener("blur", finish);
    window.addEventListener("keydown", onEscape, true);
  }

  function onmousemove(e: MouseEvent) {
    if (!turning || !el) return;
    const locked = document.pointerLockElement != null || (hold?.active() ?? false);
    const d = dragDelta(false, locked, e.clientY, last, e.movementY);
    last = e.clientY;
    if (d === 0) return;
    const per = (e.shiftKey ? 0.1 : 1) / (TRAVEL_PX * scale);
    pos = clamp(detent.step(pos, d, per), 0, 1);
    const v = valueAt(pos);
    if (v !== value) onchange(v);
  }

  function stop() {
    turning = false;
    const wasLocked = document.pointerLockElement != null;
    hold?.release();
    restoreCursor(wasLocked);
    hold = null;
    document.removeEventListener("mousemove", onmousemove);
    document.removeEventListener("mouseup", finish);
    document.removeEventListener("visibilitychange", onHidden);
    window.removeEventListener("blur", finish);
    window.removeEventListener("keydown", onEscape, true);
  }

  /** The window was hidden or deactivated while the button was held: the
   *  release would never arrive, so the turn ends here, keeping its value,
   *  rather than carrying on at the next mouse move from a stale position. */
  function onHidden() {
    if (document.visibilityState !== "visible") finish();
  }

  function finish() {
    if (turning) stop();
  }

  /** Escape, or the lock lost mid-turn: back to where the turn began. */
  function cancel() {
    if (!turning) return;
    stop();
    if (oncancel) oncancel();
    else onchange(start);
  }

  function onEscape(e: KeyboardEvent) {
    if (e.key !== "Escape" || !turning) return;
    // Only the turn is cancelled: a panel that closes on Escape stays open.
    e.stopImmediatePropagation();
    e.stopPropagation();
    e.preventDefault();
    cancel();
  }

  $effect(() => () => {
    if (turning) stop();
  });

  // ---- discrete changes ------------------------------------------------------------

  function stepBy(delta: number) {
    const next = clamp(stepTo(t, t + delta, tDefault), 0, 1);
    const v = next === tDefault ? defaultValue : valueAt(next);
    if (v !== value) onchange(v);
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return;
    e.preventDefault();
    const s = e.shiftKey ? 0.002 : 0.02;
    stepBy(e.key === "ArrowUp" ? s : -s);
  }

  $effect(() => {
    const node = el;
    if (!node) return;
    const wheel = (e: WheelEvent) => {
      e.preventDefault();
      if (e.deltaY === 0) return;
      const s = e.shiftKey ? 0.025 / 5 : 0.025;
      stepBy(e.deltaY < 0 ? s : -s);
    };
    node.addEventListener("wheel", wheel, { passive: false });
    return () => node.removeEventListener("wheel", wheel);
  });

  function oncontextmenu(e: MouseEvent) {
    openMenu(e, [{ label: `Reset to ${text(defaultValue)}`, action: () => (onreset ?? onchange)(defaultValue) }], label);
  }

  /** Presses, clicks and double-clicks on the label stay on the label. */
  const keep = (e: Event) => e.stopPropagation();
</script>

<div
  bind:this={el}
  class="knob"
  class:small
  class:turning
  class:bypassed
  role="slider"
  tabindex="0"
  aria-label={label}
  aria-valuemin={min}
  aria-valuemax={max}
  aria-valuenow={roundTo(value, 0.1)}
  aria-valuetext={text(value)}
  {onpointerdown}
  onmousedown={(e) => e.button === 0 && e.preventDefault()}
  ondblclick={() => onchange(defaultValue)}
  {onkeydown}
  {oncontextmenu}
  onpointerenter={() => (hover = true)}
  onpointerleave={() => (hover = false)}
>
  <svg class="dial" viewBox="0 0 28 28" aria-hidden="true">
    <path class="trackarc" d={arc(-135, 135)} />
    {#if t > 0.004}
      <path class="valuearc" d={arc(-135, angle)} />
    {/if}
    <circle class="cap" cx="14" cy="14" r="8.5" />
    <line class="pointer" x1="14" y1="11.5" x2="14" y2="7" transform="rotate({angle} 14 14)" />
  </svg>
  {#if hover || turning}
    <span class="caption value">{text(value)}</span>
  {:else if ontoggle}
    <button
      class="caption toggle"
      class:enabled={!bypassed}
      title="Switch {label} on or off"
      onpointerdown={keep}
      onclick={(e) => {
        keep(e);
        ontoggle?.();
      }}
      ondblclick={keep}>{label}</button
    >
  {:else}
    <span class="caption">{label}</span>
  {/if}
</div>

<style>
  .knob {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 2px;
    width: 34px;
    cursor: pointer;
    touch-action: none;
  }
  .dial {
    display: block;
    width: 28px;
    height: 28px;
    overflow: visible;
  }
  .trackarc,
  .valuearc {
    fill: none;
    stroke-width: 2;
  }
  .trackarc {
    stroke: var(--border-1);
  }
  .valuearc {
    stroke: color-mix(in srgb, var(--knob-color, var(--look-lit)) calc(var(--dim-factor, 1) * 100%), black);
  }
  .bypassed .valuearc {
    stroke: var(--text-3);
  }
  .cap {
    fill: var(--bg-3);
    stroke: var(--border-0);
    stroke-width: 1;
  }
  .turning .cap {
    stroke: color-mix(in srgb, var(--knob-color, var(--look-lit)) calc(var(--dim-factor, 1) * 100%), black);
  }
  .pointer {
    stroke: color-mix(in srgb, var(--knob-pointer, var(--look-pointer)) calc(var(--dim-factor, 1) * 100%), black);
    stroke-width: 2;
    stroke-linecap: round;
  }
  .caption {
    display: block;
    max-width: 100%;
    font-size: 10px;
    letter-spacing: 0.04em;
    line-height: 1.2;
    color: var(--text-2);
    white-space: nowrap;
  }
  .caption.value {
    font-family: var(--mono);
    font-weight: 500;
    letter-spacing: 0;
    color: var(--text-1);
  }
  .toggle {
    padding: 0 3px;
    border-radius: 2px;
  }
  .toggle.enabled {
    color: color-mix(in srgb, var(--knob-color, var(--look-lit)) calc(var(--dim-factor, 1) * 100%), black);
  }
  .toggle:hover {
    background: var(--bg-4);
    color: var(--text-1);
  }

  /* The knob row's size (chapter 50 §4.10): boxes in the row's unit,
     text in fixed px. */
  .knob.small {
    width: calc(27 * var(--u, 1px));
    gap: 1px;
  }
  .small .dial {
    width: calc(28 * var(--u, 1px));
    height: calc(28 * var(--u, 1px));
  }
  .small .caption {
    font-size: 9px;
    letter-spacing: 0.02em;
  }
  .small .toggle {
    padding: 0 1px;
  }
  .small .caption.value {
    font-size: 8px;
    letter-spacing: -0.02em;
  }
</style>
