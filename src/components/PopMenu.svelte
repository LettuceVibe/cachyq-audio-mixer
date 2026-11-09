<script lang="ts">
  /** Anchored popover menu: the trigger is a snippet, the body is children.
   *  Closes on outside pointerdown or Escape. Styling matches DeviceSelect. */
  import type { Snippet } from "svelte";
  import { applyPlacement } from "../lib/utils/placeMenu";

  interface Props {
    open: boolean;
    trigger: Snippet;
    children: Snippet;
    align?: "left" | "right";
    width?: number;
  }
  let { open = $bindable(), trigger, children, align = "left", width = 200 }: Props = $props();

  let root: HTMLDivElement;
  let menu = $state<HTMLDivElement>();
  // Keep every item on screen (below, above, or scrolling only if needed).
  $effect(() => {
    if (open && menu) applyPlacement(root, menu, 4);
  });

  function onWindowPointerDown(e: PointerEvent) {
    if (open && root && !root.contains(e.target as Node)) open = false;
  }
  function onWindowKeydown(e: KeyboardEvent) {
    if (open && e.key === "Escape") open = false;
  }
</script>

<svelte:window onpointerdown={onWindowPointerDown} onkeydown={onWindowKeydown} />

<div class="wrap" bind:this={root} data-no-drag>
  {@render trigger()}
  {#if open}
    <div class="menu" class:right={align === "right"} style:width="{width}px" role="menu" bind:this={menu}>
      {@render children()}
    </div>
  {/if}
</div>

<style>
  /* Chapter 50 §6.1. The item classes are global: consumers put their own
     rows inside the menu. */
  .wrap {
    position: relative;
  }
  .menu {
    position: absolute;
    top: calc(100% + 4px);
    left: 0;
    z-index: 40;
    display: flex;
    flex-direction: column;
    padding: 3px;
    background: var(--bg-3);
    border: 1px solid var(--border-1);
    border-radius: 6px;
    box-shadow: var(--float-shadow);
  }
  .menu.right {
    left: auto;
    right: 0;
  }
  :global(.mi) {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    padding: 5px 8px;
    border-radius: 2px;
    font-size: 11px;
    color: var(--text-2);
    text-align: left;
    white-space: nowrap;
  }
  :global(.mi:hover:not(:disabled)) {
    background: var(--bg-4);
    color: var(--text-1);
  }
  :global(.mi:disabled) {
    opacity: 0.45;
    cursor: default;
  }
  :global(.mi.danger) {
    color: var(--mute);
  }
  :global(.mi.selected) {
    color: var(--accent);
  }
  :global(.msep) {
    flex: none;
    height: 1px;
    margin: 3px -3px;
    background: var(--border-0);
  }
  :global(.mlabel) {
    padding: 4px 8px 2px;
    font-family: var(--mono);
    font-weight: 500;
    font-size: 9px;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--text-3);
  }
</style>
