<script lang="ts">
  /** Key binds (General settings): the MUTE and SOLO key of every input in
   *  one list, the same binds Easy route sets under each input (stored in
   *  `prefs.easyRoute.strips`, so the two always agree). Click a key to
   *  change it, right-click to clear; Esc cancels a wait, Backspace clears. */
  import { mixer } from "../lib/state/mixer.svelte";
  import { prefs } from "../lib/state/prefs.svelte";
  import { binding } from "../lib/state/hotkeys";
  import { ui } from "../lib/state/ui.svelte";
  import Panel from "./Panel.svelte";
  import { keyLabel, keyName, STOCK_KEYS } from "../lib/utils/easyRoute";
  import { columnKey } from "../lib/utils/looks";
  import type { StripState } from "../lib/types";

  type Control = "mute" | "solo";

  let strips = $derived.by<StripState[]>(() => {
    const groups = mixer.order.groups.filter((g) => g !== "buses") as Array<"hardware" | "virtual">;
    const ids = (groups.length ? groups : (["hardware", "virtual"] as const)).flatMap((g) => mixer.view[g]);
    const byId = new Map(mixer.strips.map((s) => [s.id, s]));
    return ids.map((id) => byId.get(id)).filter((s): s is StripState => !!s);
  });

  const keysOf = (s: StripState) => prefs.keysOf(columnKey("strip", s.label)) ?? STOCK_KEYS;
  const keyOf = (s: StripState, c: Control) => (c === "mute" ? keysOf(s).muteKey : keysOf(s).soloKey);
  const holdOf = (s: StripState, c: Control) => (c === "mute" ? keysOf(s).muteHold : keysOf(s).soloHold);

  function setKey(s: StripState, c: Control, key: string | null) {
    prefs.setKeys(columnKey("strip", s.label), c === "mute" ? { muteKey: key } : { soloKey: key });
  }
  function flipMode(s: StripState, c: Control) {
    prefs.setKeys(columnKey("strip", s.label), c === "mute" ? { muteHold: !holdOf(s, c) } : { soloHold: !holdOf(s, c) });
  }

  /** The BIND waiting for a key: `<strip id>:<control>`. */
  let waiting = $state<string | null>(null);
  $effect(() => {
    binding.active = waiting !== null;
    return () => (binding.active = false);
  });

  function startBind(s: StripState, c: Control) {
    const id = `${s.id}:${c}`;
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
        setKey(s, c, null);
        return done();
      }
      const name = keyName(e);
      if (!name) return; // a modifier alone: keep waiting
      setKey(s, c, name);
      done();
    };
    const onPress = (e: PointerEvent) => {
      if ((e.target as Element | null)?.closest(`[data-bind="${id}"]`)) return;
      done();
    };
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("pointerdown", onPress, true);
  }

  function clearBind(ev: MouseEvent, s: StripState, c: Control) {
    ev.preventDefault();
    ev.stopPropagation();
    setKey(s, c, null);
  }
</script>

{#snippet cell(s: StripState, c: Control)}
  {@const id = `${s.id}:${c}`}
  {@const key = keyOf(s, c)}
  {@const hold = holdOf(s, c)}
  <div class="cell">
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
      onclick={() => startBind(s, c)}
      oncontextmenu={(e) => clearBind(e, s, c)}>{waiting === id ? "PRESS KEY…" : key ? keyLabel(key) : "BIND"}</button
    >
    <button
      class="mode"
      class:hold
      role="switch"
      aria-checked={hold}
      aria-label="{c} mode: {hold ? 'hold' : 'toggle'}"
      title={hold ? "HOLD: on while the key is held" : "TOGGLE: each press flips it"}
      onclick={() => flipMode(s, c)}>{hold ? "HOLD" : "TOGGLE"}</button
    >
  </div>
{/snippet}

<Panel title="BINDS" width={560} onclose={() => (ui.keyBindsOpen = false)} escape={() => waiting !== null}>
  <div class="body">
    <div class="row head">
      <span>INPUT</span><span>MUTE</span><span>SOLO</span>
    </div>
    {#each strips as s (s.id)}
      <div class="row">
        <span class="name" title={s.label}>{s.label}</span>
        {@render cell(s, "mute")}
        {@render cell(s, "solo")}
      </div>
    {:else}
      <div class="empty">No inputs yet.</div>
    {/each}
  </div>
</Panel>

<style>
  .body {
    padding: 10px 14px 14px;
    max-height: 70vh;
    overflow-y: auto;
  }
  .row {
    display: grid;
    grid-template-columns: 1fr 190px 190px;
    gap: 10px;
    align-items: center;
    padding: 4px 0;
    border-bottom: 1px solid var(--border-0);
  }
  .head {
    font-family: var(--mono);
    font-size: 9px;
    letter-spacing: 0.08em;
    color: var(--text-3);
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 12px;
    color: var(--text-1);
  }
  .cell {
    display: flex;
    gap: 6px;
  }
  .bind,
  .mode {
    height: 20px;
    padding: 0 6px;
    border: 1px solid var(--border-0);
    border-radius: 2px;
    background: var(--bg-3);
    box-shadow: inset 0 1px 0 var(--hl-top);
    font-family: var(--mono);
    font-size: 9px;
    letter-spacing: 0.06em;
    color: var(--text-3);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .bind {
    flex: 1 1 auto;
    min-width: 0;
  }
  .mode {
    flex: none;
    width: 62px;
  }
  .bind:hover,
  .mode:hover {
    background: var(--bg-4);
    color: var(--text-2);
  }
  .bind.set {
    color: var(--accent);
    border-color: var(--border-1);
  }
  .mode.hold {
    color: var(--accent);
    border-color: var(--accent);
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
  .empty {
    padding: 14px 0;
    color: var(--text-3);
    font-size: 12px;
  }
</style>
