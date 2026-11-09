<script lang="ts">
  /** A pair of meter bars driven by a made-up signal, so a colour scheme can be
   *  judged in motion. Runs its own animation only while it is on screen. */
  import { onMount } from "svelte";
  import { UNLIT_ALPHA } from "../lib/state/theme";
  import { drawLedBar } from "../lib/utils/ledDraw";
  import { withAlpha } from "../lib/utils/led";

  interface Props {
    /** The 75 lights to show (the Colors panel's current column's). */
    colors: readonly string[];
  }
  let { colors }: Props = $props();
  // Read by the animation loop on every frame, so not reactive there.
  let lit: readonly string[] = [];
  let dim: readonly string[] = [];
  $effect.pre(() => {
    lit = colors;
    dim = colors.map((c) => withAlpha(c, UNLIT_ALPHA));
  });

  const W = 30;
  const H = 150;
  let canvas: HTMLCanvasElement;

  onMount(() => {
    const dpr = window.devicePixelRatio || 1;
    const ctx = canvas.getContext("2d", { alpha: false })!;
    canvas.width = Math.round(W * dpr);
    canvas.height = Math.round(H * dpr);
    const css = getComputedStyle(document.documentElement);
    const trough = css.getPropertyValue("--bg-0").trim();
    const holdColor = css.getPropertyValue("--meter-peak").trim();
    const hold = [-90, -90];
    let raf = 0;
    let last = performance.now();

    const frame = (now: number) => {
      const dt = Math.min(0.1, (now - last) / 1000);
      last = now;
      ctx.setTransform(1, 0, 0, 1, 0, 0);
      ctx.fillStyle = trough;
      ctx.fillRect(0, 0, canvas.width, canvas.height);
      const look = { lit, dim, hold: holdColor };
      for (let ch = 0; ch < 2; ch++) {
        // Slow swell with a faster flutter on top, the two channels out of step.
        const t = now / 1000 + ch * 0.7;
        const swell = 0.5 + 0.5 * Math.sin(t * 0.9);
        const level = -62 + 62 * Math.min(1, swell * 0.92 + 0.08 * Math.sin(t * 7));
        const peak = Math.min(0, level + 3);
        hold[ch] = peak >= hold[ch]! ? peak : Math.max(-90, hold[ch]! - 14 * dt);
        drawLedBar(
          ctx,
          {
            x: Math.round((ch * 15 + 3) * dpr),
            y: 0,
            w: Math.round(10 * dpr),
            h: canvas.height,
            vertical: true,
            rms: level,
            peak,
            hold: hold[ch]!,
          },
          look,
        );
      }
      raf = requestAnimationFrame(frame);
    };
    raf = requestAnimationFrame(frame);
    return () => cancelAnimationFrame(raf);
  });
</script>

<canvas bind:this={canvas} style:width="{W}px" style:height="{H}px" aria-hidden="true"></canvas>

<style>
  canvas {
    display: block;
    border: 1px solid var(--border-0);
    border-radius: 2px;
    box-sizing: content-box;
  }
</style>
