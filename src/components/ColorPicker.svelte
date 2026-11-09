<script lang="ts">
  /** The square colour graph: saturation across, brightness down, a hue bar
   *  under it and a hex field. One picker serves whichever swatch is being edited. */
  import { hexToHsv, hsvToHex, normalizeHex } from "../lib/utils/led";

  interface Props {
    /** `#RRGGBB`. */
    value: string;
    onchange: (hex: string) => void;
  }
  let { value, onchange }: Props = $props();

  // The picker keeps its own HSV: a hex colour that is black or grey has no
  // hue of its own, and round-tripping through hex would snap the hue bar to red.
  let h = $state(0);
  let s = $state(1);
  let v = $state(1);
  let lastEmitted = "";
  $effect(() => {
    const hex = normalizeHex(value);
    // Follow changes from outside (another swatch picked, a reset) — not our own echo.
    if (!hex || hex === lastEmitted) return;
    [h, s, v] = hexToHsv(hex);
  });

  function emit() {
    lastEmitted = hsvToHex(h, s, v);
    onchange(lastEmitted);
  }

  // ---- the square ----------------------------------------------------------
  const SV_W = 168;
  const SV_H = 112;
  let square: HTMLCanvasElement;
  $effect(() => {
    const ctx = square?.getContext("2d");
    if (!ctx) return;
    const dpr = window.devicePixelRatio || 1;
    square.width = SV_W * dpr;
    square.height = SV_H * dpr;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.fillStyle = hsvToHex(h, 1, 1);
    ctx.fillRect(0, 0, SV_W, SV_H);
    const white = ctx.createLinearGradient(0, 0, SV_W, 0);
    white.addColorStop(0, "#fff");
    white.addColorStop(1, "rgba(255,255,255,0)");
    ctx.fillStyle = white;
    ctx.fillRect(0, 0, SV_W, SV_H);
    const black = ctx.createLinearGradient(0, 0, 0, SV_H);
    black.addColorStop(0, "rgba(0,0,0,0)");
    black.addColorStop(1, "#000");
    ctx.fillStyle = black;
    ctx.fillRect(0, 0, SV_W, SV_H);
  });

  const clamp01 = (n: number) => Math.max(0, Math.min(1, n));
  function fromSquare(e: PointerEvent) {
    const r = square.getBoundingClientRect();
    s = clamp01((e.clientX - r.left) / r.width);
    v = clamp01(1 - (e.clientY - r.top) / r.height);
    emit();
  }
  let squareDrag = false;
  function squareDown(e: PointerEvent) {
    if (e.button !== 0) return;
    squareDrag = true;
    square.setPointerCapture(e.pointerId);
    fromSquare(e);
  }
  function squareMove(e: PointerEvent) {
    if (squareDrag) fromSquare(e);
  }

  // ---- the hue bar ---------------------------------------------------------
  let bar: HTMLDivElement;
  function fromBar(e: PointerEvent) {
    const r = bar.getBoundingClientRect();
    h = clamp01((e.clientX - r.left) / r.width) * 360;
    emit();
  }
  let barDrag = false;
  function barDown(e: PointerEvent) {
    if (e.button !== 0) return;
    barDrag = true;
    bar.setPointerCapture(e.pointerId);
    fromBar(e);
  }
  function barMove(e: PointerEvent) {
    if (barDrag) fromBar(e);
  }
  const endDrag = () => {
    squareDrag = false;
    barDrag = false;
  };

  // ---- the hex field -------------------------------------------------------
  let text = $state("");
  let typing = $state(false);
  $effect(() => {
    if (!typing) text = normalizeHex(value) ?? value;
  });
  function onhex(e: Event) {
    text = (e.currentTarget as HTMLInputElement).value;
    // Accept as soon as it is a complete colour; otherwise wait for more typing.
    const hex = normalizeHex(text.startsWith("#") ? text : `#${text}`);
    if (hex) {
      [h, s, v] = hexToHsv(hex);
      lastEmitted = hex;
      onchange(hex);
    }
  }
  function settle() {
    typing = false;
    text = normalizeHex(value) ?? value;
  }
</script>

<div class="picker">
  <div class="squarewrap">
    <canvas
      bind:this={square}
      style:width="{SV_W}px"
      style:height="{SV_H}px"
      onpointerdown={squareDown}
      onpointermove={squareMove}
      onpointerup={endDrag}
      onpointercancel={endDrag}
      aria-label="Saturation and brightness"
    ></canvas>
    <div class="mark" style:left="{s * 100}%" style:top="{(1 - v) * 100}%" style:background={hsvToHex(h, s, v)}></div>
  </div>

  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="hue" bind:this={bar} onpointerdown={barDown} onpointermove={barMove} onpointerup={endDrag} onpointercancel={endDrag} aria-label="Hue">
    <div class="hmark" style:left="{(h / 360) * 100}%"></div>
  </div>

  <label class="hex">
    <span>HEX</span>
    <input
      value={text}
      maxlength="7"
      spellcheck="false"
      aria-label="Hex colour"
      onfocus={() => (typing = true)}
      oninput={onhex}
      onblur={settle}
      onkeydown={(e) => e.key === "Enter" && (e.currentTarget as HTMLInputElement).blur()}
    />
  </label>
</div>

<style>
  /* Chapter 50 §6.3. */
  .picker {
    display: flex;
    flex-direction: column;
    gap: 8px;
    width: 168px;
  }
  .squarewrap {
    position: relative;
    width: 168px;
    height: 112px;
  }
  canvas {
    display: block;
    border: 1px solid var(--border-0);
    border-radius: 2px;
    box-sizing: border-box;
    cursor: crosshair;
    touch-action: none;
  }
  .mark {
    position: absolute;
    width: 11px;
    height: 11px;
    margin: -5.5px 0 0 -5.5px;
    box-sizing: border-box;
    border: 2px solid #fff;
    border-radius: 50%;
    box-shadow: 0 0 0 1px rgba(0, 0, 0, 0.6);
    pointer-events: none;
  }
  .hue {
    position: relative;
    height: 12px;
    width: 100%;
    box-sizing: border-box;
    border: 1px solid var(--border-0);
    border-radius: 2px;
    background: linear-gradient(to right, #f00, #ff0, #0f0, #0ff, #00f, #f0f, #f00);
    cursor: pointer;
    touch-action: none;
  }
  .hmark {
    position: absolute;
    top: -3px;
    bottom: -3px;
    width: 4px;
    margin-left: -2px;
    border-radius: 1px;
    background: #fff;
    box-shadow: 0 0 0 1px rgba(0, 0, 0, 0.6);
    pointer-events: none;
  }
  .hex {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .hex span {
    font-family: var(--mono);
    font-weight: 500;
    font-size: 9px;
    letter-spacing: 0.08em;
    color: var(--text-3);
  }
  .hex input {
    flex: 1 1 auto;
    min-width: 0;
    height: 22px;
    padding: 0 6px;
    font-family: var(--mono);
    font-weight: 500;
    font-size: 11px;
    text-transform: uppercase;
    color: var(--text-1);
    background: var(--bg-1);
    border: 1px solid var(--border-0);
    border-radius: 2px;
    box-sizing: border-box;
  }
  .hex input:focus {
    outline: none;
    border-color: var(--accent);
  }
</style>
