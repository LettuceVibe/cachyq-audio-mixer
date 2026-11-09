<script lang="ts">
  /** A column's header (chapter 50 §4.2; chapter 10 §5.3): the name row with
   *  its tools and right-click menu, then the device menu. */
  import { tick } from "svelte";
  import { mixer } from "../lib/state/mixer.svelte";
  import { openMenu, type MenuItem } from "../lib/state/ui.svelte";
  import { joinGroups } from "../lib/utils/menus";
  import type { Target } from "../lib/types";
  import DeviceMenu from "./DeviceMenu.svelte";

  interface Props {
    target: Target;
    label: string;
    /** A bus id badge ("A1"). */
    badge?: string;
    /** Input columns have the two-click reset tool. */
    onreset?: () => void;
    /** Menu items after Rename… and Minimize. */
    more: () => MenuItem[];
    /** Laid out in a line (Mini rows). */
    inline?: boolean;
  }
  let { target, label, badge, onreset, more, inline = false }: Props = $props();

  const column = $derived("strip" in target ? { strip: target.strip } : { bus: target.bus });

  // ---- rename ------------------------------------------------------------------

  let editing = $state(false);
  let draft = $state("");
  let field = $state<HTMLInputElement>();

  async function rename() {
    draft = label;
    editing = true;
    await tick();
    field?.focus();
    field?.select();
  }
  function commit() {
    if (!editing) return;
    editing = false;
    mixer.setLabel(target, draft);
  }
  function onfieldkey(e: KeyboardEvent) {
    if (e.key === "Enter") {
      e.preventDefault();
      commit();
    } else if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      editing = false;
    }
  }

  // ---- reset (asks twice) ---------------------------------------------------------

  let armed = $state(false);
  let disarm: ReturnType<typeof setTimeout> | null = null;
  function onresetclick() {
    if (!armed) {
      armed = true;
      disarm = setTimeout(() => (armed = false), 2500);
      return;
    }
    if (disarm) clearTimeout(disarm);
    armed = false;
    onreset?.();
  }
  $effect(() => () => {
    if (disarm) clearTimeout(disarm);
  });

  function minimise() {
    mixer.setFolded(column, true);
  }

  function oncontextmenu(e: MouseEvent) {
    if (editing) return;
    openMenu(
      e,
      joinGroups(
        [
          { label: "Rename…", action: () => void rename() },
          { label: "Minimize", action: minimise },
        ],
        more(),
      ),
      label,
    );
  }

  const keep = (e: Event) => e.stopPropagation();
</script>

<div class="header" class:inline>
  <div class="namerow" {oncontextmenu} role="presentation">
    {#if badge}<span class="badge">{badge}</span>{/if}
    {#if editing}
      <input
        bind:this={field}
        bind:value={draft}
        class="renamefield"
        maxlength="32"
        spellcheck="false"
        aria-label="Name"
        onkeydown={onfieldkey}
        onblur={commit}
      />
    {:else}
      <span class="name" title="{label} — double-click to rename" role="heading" aria-level="3" ondblclick={rename}
        >{label}</span
      >
      <span class="tools">
        {#if onreset}
          <button
            class="reset"
            class:armed
            title={armed ? "Click again to reset this strip" : "Reset this strip"}
            onclick={onresetclick}
            ondblclick={keep}>{armed ? "SURE?" : "↺"}</button
          >
        {/if}
        <button class="minimise" title="Minimize" aria-label="Minimize {label}" onclick={minimise} ondblclick={keep}>
          <svg viewBox="0 0 10 10" aria-hidden="true"><path d="M1 5h8" /></svg>
        </button>
      </span>
    {/if}
  </div>
  <div class="device"><DeviceMenu {target} /></div>
</div>

<style>
  .header {
    display: flex;
    flex-direction: column;
    gap: 5px;
    min-width: 0;
  }
  .header.inline {
    flex-direction: row;
    align-items: center;
    gap: var(--mini-gap);
    width: var(--row-title-w);
    flex: none;
  }
  .namerow {
    display: flex;
    align-items: baseline;
    gap: 6px;
    height: 18px;
    min-width: 0;
  }
  .inline .namerow {
    flex: 0 1 var(--row-head-w);
    align-items: center;
  }
  .inline .device {
    flex: 1 1 0;
    min-width: 0;
  }
  .badge {
    flex: none;
    font-family: var(--mono);
    font-weight: 600;
    font-size: 10px;
    letter-spacing: 0.08em;
    color: var(--accent);
  }
  .name {
    flex: 1 1 auto;
    min-width: 0;
    font-size: 12px;
    font-weight: 600;
    line-height: 18px;
    color: var(--text-1);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    cursor: default;
  }
  .tools {
    display: flex;
    align-items: center;
    gap: 3px;
    margin-left: auto;
    align-self: center;
    flex: none;
  }
  .reset {
    height: 16px;
    min-width: 18px;
    padding: 0 4px;
    background: var(--bg-3);
    border: 1px solid var(--border-0);
    border-radius: 2px;
    box-shadow: inset 0 1px 0 var(--hl-top);
    font-family: var(--mono);
    font-weight: 500;
    font-size: 10px;
    line-height: 1;
    color: var(--text-3);
  }
  .reset:hover {
    background: var(--bg-4);
    color: var(--text-2);
  }
  .reset.armed {
    background: var(--accent-glow);
    color: var(--accent);
    border-color: var(--accent);
  }
  .minimise {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 16px;
    height: 16px;
    border: 1px solid transparent;
    border-radius: 2px;
    color: var(--text-3);
  }
  .minimise svg {
    width: 10px;
    height: 10px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.4;
    stroke-linecap: round;
  }
  .minimise:hover,
  .minimise:focus-visible {
    background: var(--bg-4);
    border-color: var(--border-0);
    color: var(--text-1);
  }
  .renamefield {
    flex: 1 1 auto;
    min-width: 0;
    height: 18px;
    padding: 0 4px;
    font-size: 12px;
    font-weight: 600;
    color: var(--text-1);
    background: var(--bg-1);
    border: 1px solid var(--accent);
    border-radius: 2px;
    outline: none;
  }
</style>
