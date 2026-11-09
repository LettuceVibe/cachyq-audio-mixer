<script lang="ts">
  /** The dynamics panel (chapter 50 §4.13; chapter 10 §9.4): compressor with
   *  its transfer curve, and gate. Any change in a section switches that
   *  section on; resets leave it as it was. */
  import { mixer } from "../lib/state/mixer.svelte";
  import { openMenu, ui } from "../lib/state/ui.svelte";
  import {
    COMP_CANVAS,
    COMP_DEFAULTS,
    compDbAtX,
    compDbAtY,
    compOut,
    compX,
    compY,
    kneeDrag,
    resetCurve,
    slopeDragRatio,
  } from "../lib/utils/compCurve";
  import { KNOBS, formatDb, formatMs, formatRatio, type KnobName } from "../lib/utils/knob";
  import { clamp } from "../lib/utils/round";
  import type { CompParams, GateParams } from "../lib/types";
  import Knob from "./Knob.svelte";
  import Panel from "./Panel.svelte";

  let { strip: id }: { strip: number } = $props();

  const strip = $derived(mixer.strip(id));
  const close = () => (ui.dynStrip = null);
  const copy = <T,>(v: T): T => JSON.parse(JSON.stringify(v)) as T;

  // ---- records -------------------------------------------------------------------

  const COMP_FACTORY = {
    thresholdDb: KNOBS.compThreshold.defaultValue,
    ratio: KNOBS.compRatio.defaultValue,
    attackMs: KNOBS.compAttack.defaultValue,
    releaseMs: KNOBS.compRelease.defaultValue,
    makeupDb: KNOBS.compMakeup.defaultValue,
  };
  const GATE_FACTORY = {
    thresholdDb: KNOBS.gateThreshold.defaultValue,
    attackMs: KNOBS.gateAttack.defaultValue,
    releaseMs: KNOBS.gateRelease.defaultValue,
    holdMs: KNOBS.gateHold.defaultValue,
  };

  function setComp(patch: Partial<CompParams>) {
    if (strip) mixer.setComp(id, { ...copy(strip.comp), ...patch });
  }
  function setGate(patch: Partial<GateParams>) {
    if (strip) mixer.setGate(id, { ...copy(strip.gate), ...patch });
  }

  type CompField = "thresholdDb" | "ratio" | "makeupDb" | "attackMs" | "releaseMs";
  type GateField = "thresholdDb" | "attackMs" | "releaseMs" | "holdMs";
  const COMP_KNOBS: Array<{ label: string; knob: KnobName; field: CompField; fmt: (v: number) => string }> = [
    { label: "THRESH", knob: "compThreshold", field: "thresholdDb", fmt: formatDb },
    { label: "RATIO", knob: "compRatio", field: "ratio", fmt: formatRatio },
    { label: "MAKEUP", knob: "compMakeup", field: "makeupDb", fmt: formatDb },
    { label: "ATTACK", knob: "compAttack", field: "attackMs", fmt: formatMs },
    { label: "RELEASE", knob: "compRelease", field: "releaseMs", fmt: formatMs },
  ];
  const GATE_KNOBS: Array<{ label: string; knob: KnobName; field: GateField; fmt: (v: number) => string }> = [
    { label: "THRESH", knob: "gateThreshold", field: "thresholdDb", fmt: formatDb },
    { label: "ATTACK", knob: "gateAttack", field: "attackMs", fmt: formatMs },
    { label: "RELEASE", knob: "gateRelease", field: "releaseMs", fmt: formatMs },
    { label: "HOLD", knob: "gateHold", field: "holdMs", fmt: formatMs },
  ];

  let compBefore: CompParams | null = null;
  let gateBefore: GateParams | null = null;

  // ---- the transfer curve ------------------------------------------------------------

  let canvas = $state<HTMLCanvasElement>();
  let hot = $state<"knee" | "slope" | null>(null);
  let drag: { what: "knee" | "slope"; ox: number; oy: number; scale: number } | null = null;

  const kneeAt = (c: CompParams) => ({ x: compX(c.thresholdDb), y: compY(clamp(c.thresholdDb + c.makeupDb, -60, 0)) });
  const curveY = (c: CompParams, x: number) => compY(clamp(compOut(compDbAtX(x), c.thresholdDb, c.ratio, c.makeupDb), -60, 0));

  function zoneAt(c: CompParams, x: number, y: number): "knee" | "slope" | null {
    const k = kneeAt(c);
    if (Math.hypot(x - k.x, y - k.y) <= 14) return "knee";
    if (x > k.x + 6 && Math.abs(y - curveY(c, x)) <= 14) return "slope";
    return null;
  }

  function local(e: PointerEvent | MouseEvent): { x: number; y: number; scale: number } {
    const el = canvas!;
    const r = el.getBoundingClientRect();
    const scale = el.offsetWidth > 0 && r.width > 0 ? r.width / el.offsetWidth : 1;
    // Inside the 1 px border.
    return { x: (e.clientX - r.left) / scale - el.clientLeft, y: (e.clientY - r.top) / scale - el.clientTop, scale };
  }

  function onpointerdown(e: PointerEvent) {
    if (e.button !== 0 || !strip || !canvas) return;
    const p = local(e);
    const zone = zoneAt(strip.comp, p.x, p.y);
    if (!zone) return;
    e.preventDefault();
    canvas.setPointerCapture?.(e.pointerId);
    const k = kneeAt(strip.comp);
    drag = { what: zone, ox: zone === "knee" ? k.x - p.x : 0, oy: zone === "knee" ? k.y - p.y : 0, scale: p.scale };
    hot = zone;
  }

  function onpointermove(e: PointerEvent) {
    if (!strip || !canvas) return;
    const p = local(e);
    if (!drag) {
      hot = zoneAt(strip.comp, p.x, p.y);
      return;
    }
    const c = strip.comp;
    if (drag.what === "knee") {
      const { thresholdDb, makeupDb } = kneeDrag(compDbAtX(p.x + drag.ox), compDbAtY(p.y + drag.oy), drag.scale);
      if (thresholdDb !== c.thresholdDb || makeupDb !== c.makeupDb || !c.enabled) setComp({ thresholdDb, makeupDb, enabled: true });
    } else {
      const ratio = slopeDragRatio(compDbAtX(p.x), compDbAtY(p.y), c.thresholdDb, c.makeupDb, drag.scale);
      if (ratio !== c.ratio || !c.enabled) setComp({ ratio, enabled: true });
    }
  }

  function onpointerup(e: PointerEvent) {
    if (canvas?.hasPointerCapture?.(e.pointerId)) canvas.releasePointerCapture(e.pointerId);
    drag = null;
  }

  function oncontextmenu(e: MouseEvent) {
    openMenu(
      e,
      [
        { label: `Reset threshold to ${formatDb(COMP_DEFAULTS.thresholdDb)}`, action: () => setComp({ thresholdDb: COMP_DEFAULTS.thresholdDb }) },
        { label: `Reset makeup to ${formatDb(COMP_DEFAULTS.makeupDb)}`, action: () => setComp({ makeupDb: COMP_DEFAULTS.makeupDb }) },
        { label: `Reset ratio to ${formatRatio(COMP_DEFAULTS.ratio)}`, action: () => setComp({ ratio: COMP_DEFAULTS.ratio }) },
        { label: "Reset compressor", action: () => setComp(COMP_FACTORY) },
      ],
      "COMPRESSOR",
    );
  }

  function draw() {
    const el = canvas;
    if (!el || !strip) return;
    let ctx: CanvasRenderingContext2D | null = null;
    try {
      ctx = el.getContext("2d");
    } catch {
      return;
    }
    if (!ctx) return;
    const ratio = window.devicePixelRatio || 1;
    el.width = Math.round(COMP_CANVAS * ratio);
    el.height = Math.round(COMP_CANVAS * ratio);
    ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
    const css = getComputedStyle(document.documentElement);
    const tok = (n: string) => css.getPropertyValue(n).trim();
    const c = strip.comp;
    const on = c.enabled;
    const S = COMP_CANVAS;

    ctx.fillStyle = tok("--bg-0");
    ctx.fillRect(0, 0, S, S);
    ctx.lineWidth = 1;
    ctx.strokeStyle = "rgba(255,255,255,0.05)";
    for (const db of [-48, -36, -24, -12]) {
      const x = Math.round(compX(db)) + 0.5;
      const y = Math.round(compY(db)) + 0.5;
      ctx.beginPath();
      ctx.moveTo(x, 0);
      ctx.lineTo(x, S);
      ctx.moveTo(0, y);
      ctx.lineTo(S, y);
      ctx.stroke();
    }
    ctx.setLineDash([3, 3]);
    ctx.strokeStyle = "rgba(255,255,255,0.12)";
    ctx.beginPath();
    ctx.moveTo(compX(-60), compY(-60));
    ctx.lineTo(compX(0), compY(0));
    ctx.stroke();
    ctx.setLineDash([]);

    const k = kneeAt(c);
    const colour = on ? tok("--accent") : tok("--text-3");
    const segment = (from: number, to: number, width: number, style: string) => {
      ctx!.lineWidth = width;
      ctx!.strokeStyle = style;
      ctx!.beginPath();
      for (let x = from; x <= to; x += 2) {
        const y = curveY(c, x);
        if (x === from) ctx!.moveTo(x, y);
        else ctx!.lineTo(x, y);
      }
      ctx!.lineTo(to, curveY(c, to));
      ctx!.stroke();
    };
    segment(0, k.x, 2, colour);
    const slopeHot = hot === "slope" && on;
    segment(k.x, S, slopeHot ? 3.5 : 2, slopeHot ? tok("--accent-hot") : colour);

    const kneeHot = hot === "knee";
    if (kneeHot) {
      ctx.lineWidth = 3;
      ctx.strokeStyle = tok("--accent-glow");
      ctx.beginPath();
      ctx.arc(k.x, k.y, 11, 0, Math.PI * 2);
      ctx.stroke();
    }
    ctx.lineWidth = 2;
    ctx.fillStyle = tok("--bg-2");
    ctx.strokeStyle = !on ? tok("--text-2") : kneeHot ? tok("--accent-hot") : tok("--accent");
    ctx.beginPath();
    ctx.arc(k.x, k.y, kneeHot ? 7 : 5, 0, Math.PI * 2);
    ctx.fill();
    ctx.stroke();
  }

  $effect(() => {
    void strip?.comp.thresholdDb;
    void strip?.comp.ratio;
    void strip?.comp.makeupDb;
    void strip?.comp.enabled;
    void hot;
    draw();
  });
</script>

{#if strip}
  <Panel title="DYNAMICS" name={strip.label} width={420} onclose={close}>
    <section>
      <div class="sechead">
        <span>COMPRESSOR</span>
        <div class="tools">
          <button class="plate" onclick={() => setComp(COMP_FACTORY)}>RESET</button>
          <button class="plate" class:on={strip.comp.enabled} aria-pressed={strip.comp.enabled} onclick={() => setComp({ enabled: !strip.comp.enabled })}
            >{strip.comp.enabled ? "ON" : "OFF"}</button
          >
        </div>
      </div>
      <div class="comprow">
        <canvas
          bind:this={canvas}
          class="graph"
          class:pointer={hot !== null}
          style:width="{COMP_CANVAS}px"
          style:height="{COMP_CANVAS}px"
          title="Drag the knee for threshold and makeup, the slope for the ratio · double-click resets"
          {onpointerdown}
          {onpointermove}
          {onpointerup}
          onpointercancel={onpointerup}
          onpointerleave={() => !drag && (hot = null)}
          ondblclick={() => setComp(resetCurve(copy(strip.comp)))}
          {oncontextmenu}
        ></canvas>
        <div class="grid three">
          {#each COMP_KNOBS as k (k.label)}
            {@const spec = KNOBS[k.knob]}
            <Knob
              label={k.label}
              min={spec.min}
              max={spec.max}
              taper={spec.taper}
              step={spec.step}
              defaultValue={spec.defaultValue}
              value={strip.comp[k.field]}
              fmt={k.fmt}
              bypassed={!strip.comp.enabled}
              onchange={(v) => setComp({ [k.field]: v, enabled: true })}
              onreset={(v) => setComp({ [k.field]: v })}
              onturnstart={() => (compBefore = copy(strip.comp))}
              oncancel={() => compBefore && mixer.setComp(id, compBefore)}
            />
          {/each}
        </div>
      </div>
    </section>
    <div class="sep"></div>
    <section>
      <div class="sechead">
        <span>GATE</span>
        <div class="tools">
          <button class="plate" onclick={() => setGate(GATE_FACTORY)}>RESET</button>
          <button class="plate" class:on={strip.gate.enabled} aria-pressed={strip.gate.enabled} onclick={() => setGate({ enabled: !strip.gate.enabled })}
            >{strip.gate.enabled ? "ON" : "OFF"}</button
          >
        </div>
      </div>
      <div class="grid four">
        {#each GATE_KNOBS as k (k.label)}
          {@const spec = KNOBS[k.knob]}
          <Knob
            label={k.label}
            min={spec.min}
            max={spec.max}
            taper={spec.taper}
            step={spec.step}
            defaultValue={spec.defaultValue}
            value={strip.gate[k.field]}
            fmt={k.fmt}
            bypassed={!strip.gate.enabled}
            onchange={(v) => setGate({ [k.field]: v, enabled: true })}
            onreset={(v) => setGate({ [k.field]: v })}
            onturnstart={() => (gateBefore = copy(strip.gate))}
            oncancel={() => gateBefore && mixer.setGate(id, gateBefore)}
          />
        {/each}
      </div>
    </section>
  </Panel>
{/if}

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .sechead {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 10px;
    font-weight: 600;
    letter-spacing: 0.08em;
    color: var(--text-2);
  }
  .tools {
    display: flex;
    gap: 4px;
  }
  .tools .plate {
    height: 20px;
    padding: 0 10px;
  }
  .comprow {
    display: flex;
    align-items: flex-start;
    gap: 14px;
  }
  .graph {
    flex: none;
    display: block;
    border: 1px solid var(--border-0);
    border-radius: 2px;
    box-sizing: content-box;
    touch-action: none;
    cursor: default;
  }
  .graph.pointer {
    cursor: pointer;
  }
  .grid {
    display: grid;
    row-gap: 10px;
    column-gap: 6px;
    justify-items: center;
  }
  .grid.three {
    flex: 1 1 auto;
    grid-template-columns: repeat(3, 1fr);
  }
  .grid.four {
    grid-template-columns: repeat(4, 1fr);
  }
  .sep {
    height: 1px;
    margin: 0 -12px;
    background: var(--border-0);
  }
</style>
