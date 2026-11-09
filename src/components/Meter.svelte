<script lang="ts">
  /** A level meter (chapter 50 §4.9): two channels of the 75-light bar on an
   *  opaque canvas drawn in device pixels. Vertical meters stand beside a
   *  fader and carry a clip lamp; horizontal ones are a mini fader's track,
   *  have no lamp and let every press through to the fader. */
  import { ledColors, ledDimColors } from "../lib/state/theme";
  import { meterBank, markMeter, registerMeter } from "../lib/state/meterLoop";
  import { drawLedBar } from "../lib/utils/ledDraw";
  import type { Meter } from "../lib/utils/meters";

  interface Props {
    /** `s:<strip>`, `b:<bus>` or `a:<strip>:<app>`. */
    key: string;
    horizontal?: boolean;
  }
  let { key, horizontal = false }: Props = $props();

  let canvas = $state<HTMLCanvasElement>();
  let ctx: CanvasRenderingContext2D | null = null;
  let ratio = 1;
  let look = { bg: "#0A0B0D", lamp: "#FF2E43", peak: "rgba(255,255,255,0.85)" };

  function readLook() {
    const css = getComputedStyle(document.documentElement);
    const get = (name: string, fallback: string) => css.getPropertyValue(name).trim() || fallback;
    look = { bg: get("--bg-0", look.bg), lamp: get("--clip-lamp", look.lamp), peak: get("--meter-peak", look.peak) };
  }

  /** Backing store = rendered size × device-pixel ratio; resizing clears it. */
  function size(): boolean {
    if (!canvas) return false;
    ratio = window.devicePixelRatio || 1;
    const w = horizontal ? Math.max(1, Math.round(canvas.clientWidth * ratio)) : Math.round(10 * ratio);
    const h = horizontal ? Math.round(7 * ratio) : Math.max(1, Math.round(canvas.clientHeight * ratio));
    if (canvas.width === w && canvas.height === h) return false;
    canvas.width = w;
    canvas.height = h;
    return true;
  }

  function draw(m: Meter) {
    if (!canvas) return;
    if (!ctx) {
      try {
        ctx = canvas.getContext("2d", { alpha: false });
      } catch {
        ctx = null;
      }
      if (!ctx) return;
    }
    const W = canvas.width;
    const H = canvas.height;
    const px = (v: number) => Math.round(v * ratio);
    const colours = { lit: ledColors(key), dim: ledDimColors(key), hold: look.peak };
    ctx.fillStyle = look.bg;
    ctx.fillRect(0, 0, W, H);
    if (horizontal) {
      const row = px(3);
      const second = px(4);
      for (let ch = 0; ch < 2; ch++) {
        const y = ch === 0 ? 0 : second;
        const h = ch === 0 ? row : H - second;
        drawLedBar(ctx, { x: 0, y, w: W, h, vertical: false, rms: m.rms[ch]!, peak: m.peak[ch]!, hold: m.hold[ch]! }, colours);
      }
      return;
    }
    const lamp = px(4);
    ctx.fillStyle = m.clip ? look.lamp : "rgba(255,255,255,0.05)";
    ctx.fillRect(0, 0, W, lamp);
    const top = px(6);
    const right = px(6);
    for (let ch = 0; ch < 2; ch++) {
      const x = ch === 0 ? 0 : right;
      const w = ch === 0 ? px(4) : W - right;
      drawLedBar(ctx, { x, y: top, w, h: H - top, vertical: true, rms: m.rms[ch]!, peak: m.peak[ch]!, hold: m.hold[ch]! }, colours);
    }
  }

  $effect(() => {
    const el = canvas;
    const k = key;
    if (!el) return;
    readLook();
    size();
    const unregister = registerMeter(k, draw);
    const resize =
      typeof ResizeObserver === "function"
        ? new ResizeObserver(() => {
            if (size()) meterBank.mark(k);
          })
        : null;
    resize?.observe(el);
    // Vertical meters skip drawing while off screen and repaint on return.
    const seen =
      !horizontal && typeof IntersectionObserver === "function"
        ? new IntersectionObserver((entries) => {
            for (const e of entries) markMeter(k, e.isIntersecting);
          })
        : null;
    seen?.observe(el);
    return () => {
      resize?.disconnect();
      seen?.disconnect();
      unregister();
    };
  });

  function onclick(e: MouseEvent) {
    if (e.altKey) meterBank.clearAllClips();
    else meterBank.clearClip(key);
  }
</script>

{#if horizontal}
  <canvas class="hmeter" bind:this={canvas} aria-hidden="true"></canvas>
{:else}
  <!-- The wrapper is the layout box; the canvas is out of flow so its
       backing store can never feed back into the column's height. -->
  <div class="vmeter">
    <canvas
      bind:this={canvas}
      title="Click to clear the clip light · Alt-click clears every meter's"
      {onclick}
    ></canvas>
  </div>
{/if}

<style>
  .vmeter {
    position: relative;
    flex: none;
    width: 10px;
    height: 100%;
    min-height: var(--fader-h);
  }
  .vmeter canvas {
    position: absolute;
    left: 0;
    top: 0;
    width: 100%;
    height: 100%;
    border-radius: 1px;
    display: block;
    cursor: pointer;
  }
  .hmeter {
    display: block;
    width: 100%;
    height: 7px;
    border-radius: 1px;
    pointer-events: none;
  }
</style>
