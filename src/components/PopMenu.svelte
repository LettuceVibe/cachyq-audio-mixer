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






























































