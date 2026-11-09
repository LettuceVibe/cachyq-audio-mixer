<script lang="ts">
  /** The one right-click menu (see `openMenu` in ui.svelte.ts). Positioned at
   *  the pointer, kept inside the window, closed by any outside click, Escape,
   *  wheel or window blur. Styling matches PopMenu. */
  import { tick } from "svelte";
  import { ui } from "../lib/state/ui.svelte";

  let el = $state<HTMLDivElement>();
  let pos = $state({ x: 0, y: 0 });
  /** Index of a `confirm` item armed by its first click. */
  let armed = $state<number | null>(null);

  $effect(() => {
    const m = ui.menu;
    armed = null;
    if (!m) return;
    pos = { x: m.x, y: m.y };
    // Flip/clamp once the real size is known.
    void tick().then(() => {
      if (!el) return;
      const r = el.getBoundingClientRect();
      const x = m.x + r.width > innerWidth - 4 ? Math.max(4, m.x - r.width) : m.x;
      const y = m.y + r.height > innerHeight - 4 ? Math.max(4, m.y - r.height) : m.y;
      pos = { x, y };
    });
  });

  function close() {
    ui.menu = null;
  }
  // A click that only dismisses the menu shouldn't also act on what's under it
  // (e.g. the EQ panel's backdrop closing the panel).
  let swallowClick = false;
  function onpointerdown(e: PointerEvent) {
    // Only the very next left click is swallowed; a right-click or a press that
    // never becomes a click must not eat a later one.
    swallowClick = false;
    if (ui.menu && el && !el.contains(e.target as Node)) {
      close();
      swallowClick = e.button === 0;
      e.stopPropagation();
    }
  }
  function onclick(e: MouseEvent) {
    if (!swallowClick) return;
    swallowClick = false;
    e.stopPropagation();
    e.preventDefault();
  }
  function onkeydown(e: KeyboardEvent) {
    if (ui.menu && e.key === "Escape") {
      e.stopPropagation();
      close();
    }
  }
</script>

<svelte:window onpointerdowncapture={onpointerdown} onclickcapture={onclick} onkeydowncapture={onkeydown} onwheel={close} onblur={close} onresize={close} />

{#if ui.menu}
  <div class="menu" role="menu" bind:this={el} style:left="{pos.x}px" style:top="{pos.y}px" data-no-drag>
    {#if ui.menu.title}<div class="mlabel">{ui.menu.title}</div>{/if}
    {#each ui.menu.items as item, i}
      <button
        class="mi"
        class:danger={item.danger}
        role="menuitem"
        disabled={item.disabled}
        onclick={() => {
          if (item.disabled) return;
          if (item.confirm && armed !== i) {
            armed = i;
            return;
          }
          close();
          item.action();
        }}
      >
        {armed === i && item.confirm ? item.confirm : item.label}
      </button>
    {/each}
  </div>
{/if}

<style>
  /* Chapter 50 §6.2. */
  .menu {
    position: fixed;
    z-index: 100;
    display: flex;
    flex-direction: column;
    min-width: 150px;
    max-height: calc(100vh - 8px);
    overflow-y: auto;
    padding: 3px;
    background: var(--bg-3);
    border: 1px solid var(--border-1);
    border-radius: 6px;
    box-shadow: var(--float-shadow);
  }
  .mlabel {
    padding: 4px 8px 2px;
    font-family: var(--mono);
    font-weight: 500;
    font-size: 9px;
    letter-spacing: 0.08em;
    color: var(--text-3);
  }
  .mi {
    display: flex;
    align-items: center;
    width: 100%;
    padding: 5px 8px;
    border-radius: 2px;
    font-size: 11px;
    color: var(--text-2);
    text-align: left;
    white-space: nowrap;
  }
  .mi:hover:not(:disabled) {
    background: var(--bg-4);
    color: var(--text-1);
  }
  .mi:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .mi.danger {
    color: var(--mute);
  }
  /* An inert item without text is a separator line. */
  .mi:disabled:empty {
    flex: none;
    height: 1px;
    margin: 3px -3px;
    padding: 0;
    width: auto;
    border-radius: 0;
    opacity: 1;
    background: var(--border-0);
  }
</style>
