<script lang="ts">
  /** The meter's 75 lights laid flat, quiet at the left, to paint on.
   *
   *   drag            paint every light the pointer crosses with the brush
   *   Shift + drag    a gradient from the BOTTOM brush (where you pressed) to the TOP brush (where you are)
   *   Alt + click     pick a light's colour into the brush
   */
  import { LED_COUNT, LED_FLOOR_DB, LED_STEP_DB, mix, normalizeHex } from "../lib/utils/led";

  interface Props {
    colors: readonly string[];
    /** The BOTTOM brush (paints) and the TOP brush (the far end of a Shift-drag gradient). */
    brush: string;
    brushB: string;
    onchange: (colors: string[]) => void;
    onpick: (hex: string) => void;
  }
  let { colors, brush, brushB, onchange, onpick }: Props = $props();

  const H = 34;
  let canvas: HTMLCanvasElement;
  let width = $state(436);
  let hover = $state<number | null>(null);
  let dragging = false;
  /** Colours as they were when this drag began (a gradient is recomputed from them). */
  let base: string[] = [];
  let anchor = 0;
  let last = 0;
  let mode: "paint" | "gradient" = "paint";

  const cellAt = (e: PointerEvent): number => {
    const r = canvas.getBoundingClientRect();
    return Math.max(0, Math.min(LED_COUNT - 1, Math.floor(((e.clientX - r.left) / r.width) * LED_COUNT)));
  };

  $effect(() => {
    const ctx = canvas?.getContext("2d");
    if (!ctx) return;
    const dpr = window.devicePixelRatio || 1;
    canvas.width = Math.round(width * dpr);
    canvas.height = Math.round(H * dpr);
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.fillStyle = getComputedStyle(document.documentElement).getPropertyValue("--bg-0").trim();
    ctx.fillRect(0, 0, canvas.width, canvas.height);
    const edge = (k: number) => Math.round((k * canvas.width) / LED_COUNT);
    const gap = canvas.width / LED_COUNT >= 4 ? Math.max(1, Math.round(dpr)) : 0;
    for (let i = 0; i < LED_COUNT; i++) {
      ctx.fillStyle = colors[i] ?? "#000000";
      ctx.fillRect(edge(i), 0, edge(i + 1) - edge(i) - gap, canvas.height);
    }
    if (hover !== null) {
      ctx.strokeStyle = "#fff";
      ctx.lineWidth = Math.max(1, Math.round(dpr));
      const x = edge(hover);
      ctx.strokeRect(x + 0.5, 0.5, edge(hover + 1) - x - 1, canvas.height - 1);
    }
  });

  /** `from` blended into `to` over lights lo..hi (anchor end first). */
  function gradientOver(from: string[], a: number, b: number): string[] {
    const out = [...from];
    const [lo, hi] = [Math.min(a, b), Math.max(a, b)];
    for (let k = lo; k <= hi; k++) out[k] = a === b ? brush : mix(brush, brushB, (k - a) / (b - a));
    return out;
  }

  function down(e: PointerEvent) {
    if (e.button !== 0) return;
    const i = cellAt(e);
    if (e.altKey) {
      const hex = normalizeHex(colors[i] ?? "");
      if (hex) onpick(hex);
      return;
    }
    dragging = true;
    canvas.setPointerCapture(e.pointerId);
    base = [...colors];
    anchor = last = i;
    mode = e.shiftKey ? "gradient" : "paint";
    onchange(mode === "gradient" ? gradientOver(base, i, i) : paintRange(base, i, i));
  }

  /** `from` with lights a..b (either way round) set to the brush. */
  function paintRange(from: string[], a: number, b: number): string[] {
    const out = [...from];
    for (let k = Math.min(a, b); k <= Math.max(a, b); k++) out[k] = brush;
    return out;
  }

  function move(e: PointerEvent) {
    const i = cellAt(e);
    hover = i;
    if (!dragging) return;
    if (mode === "gradient") {
      onchange(gradientOver(base, anchor, i));
    } else if (i !== last) {
      // A quick drag skips cells between events: paint everything crossed.
      base = paintRange(base, last, i);
      last = i;
      onchange(base);
    }
  }
  const up = () => (dragging = false);
  const dbOf = (i: number) => LED_FLOOR_DB + (i + 1) * LED_STEP_DB;
</script>

<div class="wrap" bind:clientWidth={width}>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <canvas
    bind:this={canvas}
    style:width="100%"
    style:height="{H}px"
    onpointerdown={down}
    onpointermove={move}
    onpointerup={up}
    onpointercancel={up}
    onpointerleave={() => (hover = null)}
    aria-label="The meter's 75 lights"
  ></canvas>
  <div class="scale">
    <span>−60</span><span>−40</span><span>−20</span><span>0 dB</span>
  </div>
  <div class="status">
    {#if hover !== null}
      <b>LIGHT {hover + 1}</b> · {dbOf(hover).toFixed(1)} dB · {colors[hover]}
    {:else}
      <!-- Empty at rest (owner decision, 2026-11-11); the space keeps the line's height. -->
      &nbsp;
    {/if}
  </div>
</div>

<style>
  /* Chapter 50 §6.4. */
  .wrap {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  canvas {
    display: block;
    width: 100%;
    border: 1px solid var(--border-0);
    border-radius: 2px;
    box-sizing: border-box;
    cursor: crosshair;
    touch-action: none;
  }
  .scale {
    display: flex;
    justify-content: space-between;
    font-family: var(--mono);
    font-weight: 500;
    font-size: 8px;
    letter-spacing: 0.06em;
    color: var(--text-3);
  }
  .status {
    min-height: 12px;
    font-family: var(--mono);
    font-weight: 500;
    font-size: 9px;
    letter-spacing: 0.04em;
    color: var(--text-3);
  }
  .status b {
    font-weight: 600;
    color: var(--text-2);
  }
</style>
