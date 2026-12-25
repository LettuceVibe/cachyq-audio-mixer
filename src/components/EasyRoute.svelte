<script lang="ts">
  /** Easy route (owner request, 2026-11-12; the owner's diagram): the buses
   *  across the top with a connector under each, the inputs across the bottom
   *  with a SOUND OUT and a MIC IN connector on top, and a wire for every
   *  route. Drag from a connector to one of the other row to route (SOUND OUT
   *  takes the A buses, MIC IN the B buses); right-click a wire and choose
   *  Disconnect to unroute. Under
   *  each input: MUTE and SOLO, each with its TOGGLE/HOLD switch and BIND. */
  import { tick } from "svelte";
  import { mixer } from "../lib/state/mixer.svelte";
  import { prefs } from "../lib/state/prefs.svelte";
  import { binding } from "../lib/state/hotkeys";
  import { openMenu, ui } from "../lib/state/ui.svelte";
  import Panel from "./Panel.svelte";
  import { byBusOrder, kindOf } from "../lib/utils/buses";
  import { keyLabel, keyName, portOf, STOCK_KEYS, type Port } from "../lib/utils/easyRoute";
  import { columnKey, stripDimmed } from "../lib/utils/looks";
  import type { BusId, BusState, StripState } from "../lib/types";


  let stripById = $derived(new Map(mixer.strips.map((s) => [s.id, s])));
  let busById = $derived(new Map(mixer.buses.map((b) => [b.id, b])));
  /** Inputs in the rack's order (its group order, then each group's). */
  let strips = $derived.by<StripState[]>(() => {
    const groups = mixer.order.groups.filter((g) => g !== "buses") as Array<"hardware" | "virtual">;
    const ids = (groups.length ? groups : (["hardware", "virtual"] as const)).flatMap((g) => mixer.view[g]);
    return ids.map((id) => stripById.get(id)).filter((s): s is StripState => !!s);
  });
  /** A buses then B buses, as in the diagram. */
  let buses = $derived<BusState[]>(
    mixer.buses.map((b) => b.id).sort(byBusOrder).map((id) => busById.get(id)!),
  );

  // ---- connector positions ----------------------------------------------------
  // Layout px inside the canvas (the zoom root may be scaled; layout px are not).

  let canvas = $state<HTMLElement>();
  let size = $state({ w: 0, h: 0 });
  let busDots = $state<Record<string, { x: number; y: number }>>({});
  let stripDots = $state<Record<string, { x: number; y: number }>>({});
  const dotKey = (strip: number, port: Port) => `${strip}:${port}`;

  function scale(): number {
    if (!canvas || canvas.offsetWidth === 0) return 1;
    return canvas.getBoundingClientRect().width / canvas.offsetWidth || 1;
  }

  /** A client point in canvas layout px. */
  function local(x: number, y: number): { x: number; y: number } {
    const r = canvas!.getBoundingClientRect();
    const k = scale();
    return { x: (x - r.left) / k, y: (y - r.top) / k };
  }

  function measure() {
    if (!canvas) return;
    size = { w: canvas.offsetWidth, h: canvas.offsetHeight };
    const centre = (el: Element) => {
      const r = el.getBoundingClientRect();
      return local(r.left + r.width / 2, r.top + r.height / 2);
    };
    const b: Record<string, { x: number; y: number }> = {};
    for (const el of canvas.querySelectorAll<HTMLElement>("[data-bus-dot]")) b[el.dataset.busDot!] = centre(el);
    const s: Record<string, { x: number; y: number }> = {};
    for (const el of canvas.querySelectorAll<HTMLElement>("[data-strip-dot]")) s[el.dataset.stripDot!] = centre(el);
    busDots = b;
    stripDots = s;
  }

  $effect(() => {
    // Re-measure when the population or the labels change.
    void strips.map((s) => s.label).join();
    void buses.map((b) => b.label).join();
    void tick().then(measure);
  });
  $effect(() => {
    if (!canvas || typeof ResizeObserver === "undefined") return;
    const watch = new ResizeObserver(measure);
    watch.observe(canvas);
    return () => watch.disconnect();
  });

  /** Every route as a wire. */
  let wires = $derived.by(() => {
    const out: Array<{ strip: number; bus: BusId; a: { x: number; y: number }; b: { x: number; y: number } }> = [];
    for (const s of strips) {
      for (const bus of buses) {
        if (!s.routes[bus.id]) continue;
        const a = stripDots[dotKey(s.id, portOf(bus.id))];
        const b = busDots[bus.id];
        if (a && b) out.push({ strip: s.id, bus: bus.id, a, b });
      }
    }
    return out;
  });

  // ---- dragging a new wire --------------------------------------------------------

  type End = { strip: number; port: Port } | { bus: BusId };
  let drag = $state<{ from: End; at: { x: number; y: number } } | null>(null);
  let hoverEnd = $state<string | null>(null);

  const endKey = (e: End) => ("bus" in e ? `b:${e.bus}` : `s:${e.strip}:${e.port}`);
  const startOf = (e: End) => ("bus" in e ? busDots[e.bus] : stripDots[dotKey(e.strip, e.port)]);

  /** The route two ends make, if they fit together. */
  function routeOf(x: End, y: End): { strip: number; bus: BusId } | null {
    const [s, b] = "bus" in x ? [y, x] : [x, y];
    if ("bus" in s || !("bus" in b)) return null;
    return portOf(b.bus) === s.port ? { strip: s.strip, bus: b.bus } : null;
  }

  function canDrop(e: End): boolean {
    return !!drag && routeOf(drag.from, e) !== null;
  }

  function startDrag(ev: PointerEvent, from: End) {
    if (ev.button !== 0) return;
    ev.preventDefault();
    drag = { from, at: local(ev.clientX, ev.clientY) };
    const move = (m: PointerEvent) => {
      if (drag) drag = { ...drag, at: local(m.clientX, m.clientY) };
    };
    const up = (u: PointerEvent) => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", up);
      const target = u.type === "pointerup" ? endAt(u.clientX, u.clientY) : null;
      const r = drag && target ? routeOf(drag.from, target) : null;
      if (r) mixer.setRoute(r.strip, r.bus, true);
      drag = null;
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", up);
  }

  /** The connector under a client point. */
  function endAt(x: number, y: number): End | null {
    const d = document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-drop]")?.dataset.drop ?? null;
    if (!d) return null;
    if (d.startsWith("b:")) return { bus: d.slice(2) as BusId };
    const [, id, port] = d.split(":");
    return { strip: Number(id), port: port as Port };
  }

  /** A wire's right-click menu: Disconnect is the only way to unroute here. */
  function wireMenu(e: MouseEvent, strip: number, bus: BusId) {
    const name = mixer.strip(strip)?.label ?? "";
    openMenu(e, [{ label: "Disconnect", danger: true, action: () => mixer.setRoute(strip, bus, false) }], `${name} → ${bus}`);
  }

  // ---- MUTE / SOLO --------------------------------------------------------------

  const keysOf = (s: StripState) => prefs.keysOf(columnKey("strip", s.label)) ?? STOCK_KEYS;

  /** A press on the MUTE or SOLO plate: a toggle flips, a hold is on until the
   *  button comes up. */
  function pressControl(ev: PointerEvent, s: StripState, control: "mute" | "solo") {
    if (ev.button !== 0) return;
    const hold = control === "mute" ? keysOf(s).muteHold : keysOf(s).soloHold;
    const set = (on: boolean) => (control === "mute" ? mixer.setMute({ strip: s.id }, on) : mixer.setSolo(s.id, on));
    const now = control === "mute" ? s.mute : s.solo;
    if (!hold) {
      set(!now);
      return;
    }
    set(true);
    const up = () => {
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", up);
      set(false);
    };
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", up);
  }

  function flipMode(s: StripState, control: "mute" | "solo") {
    const k = keysOf(s);
    const col = columnKey("strip", s.label);
    if (control === "mute") prefs.setKeys(col, { muteHold: !k.muteHold });
    else prefs.setKeys(col, { soloHold: !k.soloHold });
  }

  // ---- BIND -----------------------------------------------------------------------

  /** The BIND waiting for a key: `<strip id>:<control>`. */
  let waiting = $state<string | null>(null);
  $effect(() => {
    binding.active = waiting !== null;
    return () => (binding.active = false);
  });

  function bindKey(s: StripState, control: "mute" | "solo", key: string | null) {
    const col = columnKey("strip", s.label);
    prefs.setKeys(col, control === "mute" ? { muteKey: key } : { soloKey: key });
  }

  function startBind(s: StripState, control: "mute" | "solo") {
    const id = `${s.id}:${control}`;
    if (waiting === id) {
      waiting = null;
      return;
    }
    waiting = id;
    const done = () => {
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("pointerdown", onPress, true);
      if (waiting === id) waiting = null;
    };
    const onKey = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.code === "Escape") return done();
      if (e.code === "Backspace" || e.code === "Delete") {
        bindKey(s, control, null);
        return done();
      }
      const name = keyName(e);
      if (!name) return; // a modifier alone: keep waiting
      bindKey(s, control, name);
      done();
    };
    // Any press elsewhere ends the wait; the BIND button's own click toggles it.
    const onPress = (e: PointerEvent) => {
      if ((e.target as Element | null)?.closest(`[data-bind="${id}"]`)) return;
      done();
    };
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("pointerdown", onPress, true);
  }

  // ---- reset (asks first) -----------------------------------------------------

  /** The reset waiting for its second click: `<strip id>:<control>`. */
  let armed = $state<string | null>(null);
  let disarmTimer: ReturnType<typeof setTimeout> | undefined;
  function disarmSoon(ms = 1500) {
    clearTimeout(disarmTimer);
    disarmTimer = setTimeout(() => (armed = null), ms);
  }

  /** First click asks ("SURE?"); the second puts the control back to no key
   *  and TOGGLE. */
  function resetControl(s: StripState, control: "mute" | "solo") {
    const id = `${s.id}:${control}`;
    if (armed !== id) {
      armed = id;
      disarmSoon(4000);
      return;
    }
    clearTimeout(disarmTimer);
    armed = null;
    const col = columnKey("strip", s.label);
    prefs.setKeys(col, control === "mute" ? { muteKey: null, muteHold: false } : { soloKey: null, soloHold: false });
  }

  function clearBind(ev: MouseEvent, s: StripState, control: "mute" | "solo") {
    ev.preventDefault();
    ev.stopPropagation();
    bindKey(s, control, null);
  }
</script>

{#snippet speaker()}
  <svg viewBox="0 0 24 24" aria-hidden="true">
    <path d="M3 9h4l5-4v14l-5-4H3z" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round" />
    <path d="M15.5 9a4 4 0 0 1 0 6M18 6.5a7.5 7.5 0 0 1 0 11" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
  </svg>
{/snippet}
{#snippet mic()}
  <svg viewBox="0 0 24 24" aria-hidden="true">
    <rect x="8.5" y="3" width="7" height="12" rx="3.5" fill="none" stroke="currentColor" stroke-width="1.6" />
    <path d="M5.5 11.5a6.5 6.5 0 0 0 13 0M12 18v3M9 21h6" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
  </svg>
{/snippet}

{#snippet control(s: StripState, which: "mute" | "solo")}
  {@const k = keysOf(s)}
  {@const hold = which === "mute" ? k.muteHold : k.soloHold}
  {@const key = which === "mute" ? k.muteKey : k.soloKey}
  {@const lit = which === "mute" ? s.mute : s.solo}
  {@const id = `${s.id}:${which}`}
  <div class="ctl">
    <button
      class="plate {which}"
      class:lit
      aria-pressed={lit}
      title={hold ? `${which === "mute" ? "Mute" : "Solo"} while held` : which === "mute" ? "Mute" : "Solo"}
      onpointerdown={(e) => pressControl(e, s, which)}>{which.toUpperCase()}</button
    >
    <button
      class="mode"
      class:hold
      role="switch"
      aria-checked={hold}
      aria-label="{which === 'mute' ? 'Mute' : 'Solo'} mode: {hold ? 'hold' : 'toggle'}"
      title={hold ? "HOLD: on while the key or button is held" : "TOGGLE: each press flips it"}
      onclick={() => flipMode(s, which)}
    >
      <span class="word">{hold ? "HOLD" : "TOGGLE"}</span>
      <span class="knob"></span>
    </button>
    <button
      class="bind"
      class:set={!!key}
      class:waiting={waiting === id}
      data-bind={id}
      title={waiting === id
        ? "Press a key (with Ctrl, Alt, Shift or Super if you like). Esc cancels, Backspace clears."
        : key
          ? `${keyLabel(key)}: click to change, right-click to clear`
          : "Bind a key"}
      onclick={() => startBind(s, which)}
      oncontextmenu={(e) => clearBind(e, s, which)}>{waiting === id ? "PRESS KEY…" : key ? keyLabel(key) : "BIND"}</button
    >
    <button
      class="reset"
      class:armed={armed === id}
      title={armed === id ? "Click again to reset" : `Reset ${which === "mute" ? "MUTE" : "SOLO"}: no key, TOGGLE`}
      aria-label={armed === id ? "Are you sure? Click again to reset" : `Reset ${which}`}
      onclick={() => resetControl(s, which)}
      onpointerleave={() => armed === id && disarmSoon()}
    >
      {#if armed === id}SURE?{:else}<svg viewBox="0 0 12 12" aria-hidden="true"
          ><path d="M2.6 6.6A3.6 3.6 0 1 0 3.7 3.3" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" /><path
            d="M2.2 1.6v2.6h2.6"
            fill="none"
            stroke="currentColor"
            stroke-width="1.3"
            stroke-linecap="round"
            stroke-linejoin="round"
          /></svg
        >{/if}
    </button>
  </div>
{/snippet}

{#snippet onSwitch()}
  <button
    class="onswitch"
    role="switch"
    aria-checked={prefs.easyRoute.on}
    title={prefs.easyRoute.on ? "Easy route is on: click to turn it off" : "Easy route is off: click to turn it on"}
    onclick={() => prefs.setEasyRoute(!prefs.easyRoute.on)}
  >
    <span class="track" class:on={prefs.easyRoute.on}></span>
    <span class="onword">{prefs.easyRoute.on ? "ON" : "OFF"}</span>
  </button>
{/snippet}

<Panel title="EASY ROUTE" width={1100} onclose={() => (ui.easyRouteOpen = false)} escape={() => waiting !== null} afterTitle={onSwitch}>
<div class="easy">
  <div class="canvas" bind:this={canvas} style:--n={Math.max(strips.length, 1)}>
    <svg class="wires" width={size.w} height={size.h} viewBox="0 0 {size.w} {size.h}" aria-hidden="true">
      {#each wires as w (`${w.strip}-${w.bus}`)}
        <g class="wire" class:b={kindOf(w.bus) === "B"}>
          <line class="glow" x1={w.a.x} y1={w.a.y} x2={w.b.x} y2={w.b.y} />
          <line class="core" x1={w.a.x} y1={w.a.y} x2={w.b.x} y2={w.b.y} />
          <line
            class="hit"
            x1={w.a.x}
            y1={w.a.y}
            x2={w.b.x}
            y2={w.b.y}
            role="button"
            tabindex="-1"
            aria-label="Route to {w.bus}"
            oncontextmenu={(e) => wireMenu(e, w.strip, w.bus)}
          >
            <title>Right-click to disconnect</title>
          </line>
        </g>
      {/each}
      {#if drag}
        {@const a = startOf(drag.from)}
        {#if a}<line class="pending" x1={a.x} y1={a.y} x2={drag.at.x} y2={drag.at.y} />{/if}
      {/if}
    </svg>

    <div class="buses">
      {#each buses as b (b.id)}
        {@const end = { bus: b.id }}
        <div class="bus" class:off={!b.online}>
          <div class="bplate" title={b.label}>{b.label}</div>
          <div class="bicon">
            {#if kindOf(b.id) === "A"}{@render speaker()}{:else}{@render mic()}{/if}
          </div>
          <span class="bid">{b.id}</span>
          <button
            class="dot"
            class:target={canDrop(end)}
            class:hot={hoverEnd === endKey(end) && canDrop(end)}
            data-bus-dot={b.id}
            data-drop={endKey(end)}
            aria-label="{b.id} {b.label} connector"
            title="Drag to {kindOf(b.id) === 'A' ? 'a SOUND OUT' : 'a MIC IN'} to route"
            onpointerdown={(e) => startDrag(e, end)}
            onpointerenter={() => (hoverEnd = endKey(end))}
            onpointerleave={() => (hoverEnd = null)}
          ></button>
        </div>
      {/each}
    </div>

    <div class="wirespace"></div>

    <div class="strips">
      {#each strips as s (s.id)}
        <div class="strip" class:off={stripDimmed(s)}>
          <div class="ports">
            {#each [["out", "SOUND OUT", "A"], ["mic", "MIC IN", "B"]] as [port, label, letter] (port)}
              {@const end = { strip: s.id, port: port as Port }}
              <div class="port">
                <button
                  class="dot lettered"
                  class:target={canDrop(end)}
                  class:hot={hoverEnd === endKey(end) && canDrop(end)}
                  data-strip-dot={dotKey(s.id, port as Port)}
                  data-drop={endKey(end)}
                  aria-label="{s.label} {label} connector"
                  title="Drag to {port === 'out' ? 'an A bus' : 'a B bus'} to route"
                  onpointerdown={(e) => startDrag(e, end)}
                  onpointerenter={() => (hoverEnd = endKey(end))}
                  onpointerleave={() => (hoverEnd = null)}>{letter}</button
                >
                <span class="picon">{#if port === "out"}{@render speaker()}{:else}{@render mic()}{/if}</span>
                <span class="plabel">{label}</span>
              </div>
            {/each}
          </div>
          <div class="name" title={s.label}>{s.label}</div>
          <div class="ctls">
            {@render control(s, "mute")}
            {@render control(s, "solo")}
          </div>
        </div>
      {/each}
    </div>
  </div>
</div>
</Panel>

<style>
  .easy {
    height: min(560px, calc(100vh / var(--ui-zoom, 1) - 90px));
    min-height: 200px;
    overflow: auto;
    border: 1px solid var(--border-0);
    border-radius: 3px;
    background: var(--bg-1);
    background-image:
      linear-gradient(var(--haze) 1px, transparent 1px),
      linear-gradient(90deg, var(--haze) 1px, transparent 1px);
    background-size: 24px 24px;
  }
  .canvas {
    position: relative;
    display: flex;
    flex-direction: column;
    min-height: 100%;
    min-width: calc(var(--n) * 150px + 32px);
    padding: 12px 16px 12px;
    box-sizing: border-box;
    font-family: var(--mono);
    user-select: none;
  }

  /* ---- wires ---- */
  .wires {
    position: absolute;
    inset: 0;
    z-index: 1;
    pointer-events: none;
    overflow: visible;
  }
  .wire line {
    stroke-linecap: round;
  }
  .wire .glow {
    stroke: var(--btn-a, var(--accent));
    stroke-width: 5;
    opacity: 0.22;
  }
  .wire .core {
    stroke: var(--btn-a, var(--accent));
    stroke-width: 1.6;
  }
  .wire.b .glow,
  .wire.b .core {
    stroke: var(--btn-b, var(--accent));
  }
  .wire .hit {
    stroke: transparent;
    stroke-width: 10;
    pointer-events: stroke;
    cursor: context-menu;
  }
  /* Hover only brightens: disconnecting is on the right-click menu. */
  .wire:has(.hit:hover) .core {
    stroke: var(--accent-hot);
    stroke-width: 2.2;
  }
  .wire:has(.hit:hover) .glow {
    opacity: 0.45;
  }
  .pending {
    stroke: var(--accent-hot);
    stroke-width: 1.6;
    stroke-dasharray: 5 4;
    stroke-linecap: round;
  }

  /* ---- connectors ---- */
  .dot {
    position: relative;
    z-index: 2;
    width: 12px;
    height: 12px;
    padding: 0;
    border-radius: 50%;
    border: 1.5px solid var(--accent);
    background: var(--bg-1);
    box-shadow: 0 0 6px var(--neon-glow);
    cursor: crosshair;
  }
  .dot.lettered {
    width: 20px;
    height: 20px;
    font-family: var(--mono);
    font-weight: 600;
    font-size: 10px;
    line-height: 1;
    color: var(--text-1);
  }
  .dot:hover,
  .dot.target {
    background: var(--accent-glow);
    border-color: var(--accent-hot);
  }
  .dot.hot {
    background: var(--accent);
    color: var(--bg-1);
    box-shadow: 0 0 10px var(--accent);
  }

  /* ---- buses (top row) ---- */
  .buses {
    display: flex;
    justify-content: space-around;
    gap: 12px;
  }
  .bus {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    flex: 0 1 150px;
    min-width: 0;
  }
  .bplate {
    max-width: 100%;
    padding: 3px 12px;
    border: 1px solid var(--border-1);
    border-radius: 6px;
    background: var(--bg-2);
    box-shadow: 0 0 6px var(--neon-glow);
    color: var(--text-1);
    font-size: 10px;
    font-weight: 500;
    letter-spacing: 0.1em;
    text-transform: uppercase;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .bicon {
    width: 40px;
    height: 40px;
    color: var(--accent);
    filter: drop-shadow(0 0 4px var(--neon-glow));
  }
  .bicon svg {
    width: 100%;
    height: 100%;
  }
  .bid {
    margin-top: -4px;
    font-size: 11px;
    font-weight: 600;
    color: var(--text-1);
  }
  .bus.off .bicon,
  .bus.off .bplate {
    opacity: 0.45;
  }

  .wirespace {
    flex: 1 1 auto;
    min-height: 90px;
  }

  /* ---- inputs (bottom row) ---- */
  .strips {
    display: flex;
    justify-content: center;
    gap: 14px;
    padding-top: 20px;
  }
  .strip {
    flex: 1 1 0;
    min-width: 136px;
    max-width: 190px;
    display: flex;
    flex-direction: column;
    background: var(--bg-2);
    border: 1px solid var(--border-1);
    border-radius: 3px;
    box-shadow:
      inset 0 1px 0 var(--hl-top),
      0 0 8px var(--haze);
  }
  .strip.off {
    opacity: 0.6;
  }
  .ports {
    display: grid;
    grid-template-columns: 1fr 1fr;
    border-bottom: 1px solid var(--border-1);
  }
  .port {
    position: relative;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 4px;
    height: 22px;
    padding: 0 3px;
    min-width: 0;
  }
  .port + .port {
    border-left: 1px solid var(--border-1);
  }
  .port .dot {
    position: absolute;
    left: 50%;
    top: -1px;
    transform: translate(-50%, -100%);
  }
  .picon {
    flex: none;
    width: 11px;
    height: 11px;
    color: var(--text-3);
  }
  .picon svg {
    width: 100%;
    height: 100%;
    display: block;
  }
  .plabel {
    font-size: 9px;
    letter-spacing: 0.04em;
    color: var(--text-2);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .name {
    padding: 5px 6px;
    border-bottom: 1px solid var(--border-1);
    text-align: center;
    font-family: var(--ui);
    font-size: 13px;
    font-weight: 600;
    color: var(--text-1);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .ctls {
    display: grid;
    grid-template-columns: 1fr 1fr;
  }
  .ctl {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 3px;
    padding: 4px;
    min-width: 0;
  }
  .ctl + .ctl {
    border-left: 1px solid var(--border-0);
  }
  .ctl {
    display: grid;
    grid-template-columns: 1fr auto;
  }
  .ctl .plate,
  .ctl .mode {
    grid-column: 1 / -1;
  }
  .reset {
    min-width: 15px;
    height: 15px;
    padding: 0 2px;
    display: flex;
    align-items: center;
    justify-content: center;
    border: 1px solid var(--border-0);
    border-radius: 2px;
    background: var(--bg-3);
    color: var(--text-3);
    font-family: var(--mono);
    font-size: 7.5px;
    font-weight: 600;
    letter-spacing: 0.04em;
  }
  .reset svg {
    width: 9px;
    height: 9px;
  }
  .reset:hover {
    background: var(--bg-4);
    color: var(--text-1);
  }
  .reset.armed {
    color: var(--mute);
    border-color: var(--mute);
    background: color-mix(in srgb, var(--mute) 14%, transparent);
  }

  /* The switch beside the window's title. */
  .onswitch {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    margin-left: 10px;
    padding: 0;
    vertical-align: middle;
    background: none;
    border: 0;
    cursor: pointer;
  }
  .onswitch .track {
    position: relative;
    width: 24px;
    height: 13px;
    border-radius: 7px;
    background: var(--bg-1);
    border: 1px solid var(--border-1);
  }
  .onswitch .track::after {
    content: "";
    position: absolute;
    top: 1px;
    left: 1px;
    width: 9px;
    height: 9px;
    border-radius: 50%;
    background: var(--text-3);
    transition: transform 120ms;
  }
  .onswitch .track.on {
    background: var(--accent-glow);
    border-color: var(--accent);
  }
  .onswitch .track.on::after {
    transform: translateX(11px);
    background: var(--accent);
  }
  .onword {
    font-family: var(--mono);
    font-size: 9px;
    letter-spacing: 0.08em;
    color: var(--text-3);
  }

  .plate,
  .bind {
    min-width: 0;
    padding: 0 2px;
    border: 1px solid var(--border-0);
    border-radius: 2px;
    background: var(--bg-3);
    box-shadow: inset 0 1px 0 var(--hl-top);
    font-family: var(--mono);
    color: var(--text-3);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .plate {
    height: 20px;
    font-size: 10px;
    font-weight: 600;
    letter-spacing: 0.08em;
  }
  .plate:hover,
  .bind:hover {
    background: var(--bg-4);
    color: var(--text-2);
  }
  .plate.lit {
    background: color-mix(in srgb, var(--lit) 14%, transparent);
    color: var(--lit);
    border-color: var(--lit);
    filter: brightness(var(--dim-factor, 1));
  }
  .plate.mute.lit {
    --lit: var(--btn-mute, var(--look-lit));
  }
  .plate.solo.lit {
    --lit: var(--btn-solo, var(--look-lit));
  }
  .bind {
    height: 15px;
    font-size: 8px;
    letter-spacing: 0.06em;
  }
  .bind.set {
    color: var(--accent);
    border-color: var(--border-1);
  }
  .bind.waiting {
    color: var(--accent-hot);
    border-color: var(--accent);
    animation: blink 1s steps(2) infinite;
  }
  @keyframes blink {
    50% {
      background: var(--accent-glow);
    }
  }

  /* TOGGLE / HOLD: the word sits on the side the knob is not on. */
  .mode {
    position: relative;
    height: 15px;
    padding: 0;
    border: 1px solid var(--accent);
    border-radius: 8px;
    background: var(--bg-1);
    box-shadow: 0 0 4px var(--neon-glow);
    cursor: pointer;
  }
  .mode .word {
    position: absolute;
    top: 0;
    bottom: 0;
    left: 6px;
    right: 15px;
    display: flex;
    align-items: center;
    justify-content: center;
    font-family: var(--mono);
    font-size: 7.5px;
    font-weight: 600;
    letter-spacing: 0.06em;
    color: var(--text-1);
  }
  .mode .knob {
    position: absolute;
    top: 1.5px;
    right: 2px;
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--text-1);
    box-shadow: 0 0 4px var(--accent);
    transition: right 120ms, left 120ms;
  }
  .mode.hold .word {
    left: 15px;
    right: 6px;
  }
  .mode.hold .knob {
    right: auto;
    left: 2px;
  }
</style>
