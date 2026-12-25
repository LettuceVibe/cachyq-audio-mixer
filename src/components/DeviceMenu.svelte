<script lang="ts">
  /** A column's device menu (chapter 50 §4.3; chapter 10 §5.4, §6.3). A
   *  hardware strip and an A bus choose a device; a virtual strip and a B bus
   *  show the apps that could play or record there. Which list a column gets
   *  follows its kind only. Picking leaves the list open; the trigger, a
   *  press outside or Escape closes it. In the full layout its root carries
   *  the column's `data-faders` marker (chapter 50 §3.7), so the column is
   *  picked up only above the menu's top edge. */
  import { busNode, mixer, stripNode } from "../lib/state/mixer.svelte";
  import { kindOf } from "../lib/utils/buses";
  import { applyPlacement } from "../lib/utils/placeMenu";
  import { appMenu } from "../lib/utils/streams";
  import type { StreamKind, Target } from "../lib/types";

  let { target, faders = false }: { target: Target; faders?: boolean } = $props();

  interface Option {
    key: string;
    label: string;
    note?: string;
    selected: boolean;
    pick: () => void;
  }

  const strip = $derived("strip" in target ? mixer.strip(target.strip) : undefined);
  const bus = $derived("bus" in target ? mixer.bus(target.bus) : undefined);
  /** Device list (hardware strip, A bus) or apps list (virtual strip, B bus). */
  const devices = $derived(strip ? strip.kind === "hardware" : bus ? kindOf(bus.id) === "A" : false);

  const view = $derived.by(() => {
    if (devices) {
      const list = strip ? mixer.sources : mixer.sinks;
      const current = strip ? strip.hwKey : (bus?.targetHwKey ?? null);
      const choose = (key: string | null) => {
        if (strip) mixer.setStripDevice(strip.id, key);
        else if (bus) mixer.setBusTarget(bus.id, key);
      };
      const options: Option[] = [
        { key: "", label: "None", selected: current === null, pick: () => choose(null) },
        ...list.map((d) => ({ key: d.nodeName, label: d.description, selected: d.nodeName === current, pick: () => choose(d.nodeName) })),
      ];
      // A missing device shows its internal name (chapter 10 §5.10).
      const display = current === null ? "None selected" : (list.find((d) => d.nodeName === current)?.description ?? current);
      return { heading: null, options, display, empty: null };
    }
    const kind: StreamKind = strip ? "playback" : "record";
    const node = strip ? stripNode(strip.id) : bus ? busNode(bus.id) : "";
    // A mini strip keeps its quiet ticked apps listed (chapter 10 §5.4).
    const menu = appMenu(mixer.apps, kind, node, mixer.quietApps, strip?.mini ?? false);
    const here = new Set(menu.selected);
    const options: Option[] = [
      {
        key: "",
        label: "None",
        selected: false,
        pick: () => {
          for (const id of here) mixer.assignApp(id, kind, null);
        },
      },
      ...menu.options.map((o) => ({
        key: o.value,
        label: o.label,
        note: o.note,
        selected: here.has(o.value),
        pick: () => mixer.assignApp(o.value, kind, here.has(o.value) ? null : node),
      })),
    ];
    return { heading: "Available apps", options, display: menu.display, empty: menu.options.length === 0 ? "No apps open" : null };
  });

  let open = $state(false);
  let root = $state<HTMLDivElement>();
  let trigger = $state<HTMLButtonElement>();
  let list = $state<HTMLDivElement>();

  $effect(() => {
    if (open && list && trigger) applyPlacement(trigger, list, 2);
  });

  function onWindowPointerDown(e: PointerEvent) {
    if (open && root && !root.contains(e.target as Node)) open = false;
  }
  function onWindowKeydown(e: KeyboardEvent) {
    if (open && e.key === "Escape") open = false;
  }
</script>

<svelte:window onpointerdown={onWindowPointerDown} onkeydown={onWindowKeydown} />

<div class="devicemenu" data-faders={faders ? "" : undefined} bind:this={root}>
  <button
    bind:this={trigger}
    class="trigger"
    aria-haspopup="listbox"
    aria-expanded={open}
    title={view.display}
    onclick={() => (open = !open)}
  >
    <span class="current">{view.display}</span>
    <svg class="chev" viewBox="0 0 10 10" aria-hidden="true"><path d="M2 3.5 5 6.5 8 3.5" /></svg>
  </button>
  {#if open}
    <div class="list" role="listbox" bind:this={list}>
      {#if view.heading}<div class="heading">{view.heading}</div>{/if}
      {#each view.options as o (o.key)}
        <div
          class="option"
          class:selected={o.selected}
          role="option"
          aria-selected={o.selected}
          tabindex="-1"
          onclick={o.pick}
          onkeydown={(e) => (e.key === "Enter" || e.key === " ") && o.pick()}
        >
          <span class="label">{o.label}</span>
          {#if o.note}<span class="note">{o.note}</span>{/if}
        </div>
      {/each}
      {#if view.empty}<div class="empty">{view.empty}</div>{/if}
    </div>
  {/if}
</div>

<style>
  .devicemenu {
    position: relative;
    min-width: 0;
  }
  .trigger {
    display: flex;
    align-items: center;
    gap: 4px;
    width: 100%;
    height: 22px;
    padding: 0 6px;
    background: var(--bg-3);
    border: 1px solid var(--border-0);
    border-radius: 2px;
    box-shadow: inset 0 1px 0 var(--hl-top);
    font-size: 11px;
    color: var(--text-2);
    text-align: left;
  }
  .trigger:hover:not(:disabled) {
    background: var(--bg-4);
    color: var(--text-1);
  }
  .trigger:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .current {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .chev {
    flex: none;
    width: 10px;
    height: 10px;
    fill: none;
    stroke: var(--text-3);
    stroke-width: 1.25;
  }
  .list {
    position: absolute;
    top: calc(100% + 2px);
    left: 0;
    z-index: 30;
    display: flex;
    flex-direction: column;
    min-width: 100%;
    max-width: 220px;
    width: max-content;
    padding: 3px;
    background: var(--bg-3);
    border: 1px solid var(--border-1);
    border-radius: 6px;
    box-shadow: var(--float-shadow);
  }
  .heading {
    padding: 4px 8px 2px;
    font-family: var(--mono);
    font-weight: 500;
    font-size: 9px;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--text-3);
  }
  .option {
    display: flex;
    align-items: baseline;
    gap: 8px;
    padding: 5px 8px;
    border-radius: 2px;
    font-size: 11px;
    color: var(--text-2);
    white-space: nowrap;
    cursor: pointer;
  }
  .option:hover {
    background: var(--bg-4);
    color: var(--text-1);
  }
  /* The chosen device or apps glow in the column's button colour (owner
     request, 2026-11-12), lit like a lit button. */
  .option.selected {
    --lit: var(--btn-a, var(--look-lit));
    color: var(--lit);
    background: color-mix(in srgb, var(--lit) 14%, transparent);
    box-shadow:
      inset 0 0 0 1px var(--lit),
      0 0 6px color-mix(in srgb, var(--lit) 55%, transparent);
    text-shadow: 0 0 6px color-mix(in srgb, var(--lit) 70%, transparent);
    filter: brightness(var(--dim-factor, 1));
  }
  .option.selected + .option.selected {
    margin-top: 2px;
  }
  .label {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .note {
    flex: none;
    font-family: var(--mono);
    font-weight: 500;
    font-size: 9px;
    color: var(--note-playing);
    opacity: 0.8;
  }
  .empty {
    padding: 5px 8px;
    font-size: 11px;
    color: var(--text-3);
    white-space: nowrap;
  }
</style>
