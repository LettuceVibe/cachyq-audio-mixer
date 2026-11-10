<script lang="ts">
  /** A column's header (chapter 50 §3.4, §4.2; chapter 10 §5.3). It is drawn
   *  as one of three parts:
   *  - `card` (full layout): the name row with its tools and right-click
   *    menu, then the device menu, which carries the column's `data-faders`;
   *  - `tab` (Mini rows): the row tab hanging from the card's top edge, with
   *    the badge, the name and the tools (reset, minimise: owner request,
   *    2026-11-10); it renames, opens the column's menu and is the row's only
   *    drag handle (`data-grip`), except where a tool is;
   *  - `line` (Mini rows): the header part of the title line, the device menu
   *    alone, `--row-title-w` wide. */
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
    more?: () => MenuItem[];
    /** Which part to draw (see above). */
    part?: "card" | "tab" | "line";
  }
  let { target, label, badge, onreset, more = () => [], part = "card" }: Props = $props();

  const column = $derived("strip" in target ? { strip: target.strip } : { bus: target.bus });

  // ---- rename ------------------------------------------------------------------

  let editing = $state(false);
  let draft = $state("");
  let field = $state<HTMLInputElement>();

  async function rename() {
    if (editing) return;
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
  /** A right-click on a tool opens no menu, neither the row's nor the group's
   *  (chapter 50 §3.4): the default is prevented and the event stopped. */
  const nomenu = (e: Event) => {
    e.preventDefault();
    e.stopPropagation();
  };
</script>

{#snippet tools(onrow = false)}
  <span class="tools" class:onrow>
    {#if onreset}
      <button
        class="reset"
        class:armed
        title={armed ? "Click again to reset this strip" : "Reset this strip"}
        onclick={onresetclick}
        ondblclick={keep}
        oncontextmenu={onrow ? nomenu : undefined}>{armed ? "SURE?" : "↺"}</button
      >
    {/if}
    <button
      class="minimise"
      title="Minimize"
      aria-label="Minimize {label}"
      onclick={minimise}
      ondblclick={keep}
      oncontextmenu={onrow ? nomenu : undefined}
    >
      {#if onrow}
        <svg viewBox="0 0 9 9" aria-hidden="true"><path d="M1 4.5h7" /></svg>
      {:else}
        <svg viewBox="0 0 10 10" aria-hidden="true"><path d="M1 5h8" /></svg>
      {/if}
    </button>
  </span>
{/snippet}

{#snippet renameField(cls: string)}
  <input
    bind:this={field}
    bind:value={draft}
    class={cls}
    maxlength="32"
    spellcheck="false"
    aria-label="Name"
    onkeydown={onfieldkey}
    onblur={commit}
  />
{/snippet}

{#if part === "tab"}
  <!-- The row tab (chapter 50 §3.4): the name in every respect, and the row's
       only drag handle. It is not a control, so the reorder helper lets a
       press on it pick the row up; the rename field inside is an input, and
       the tools after the name are buttons, which never start a drag. -->
  <div
    class="name rowtab"
    class:editing
    data-grip
    title={editing ? undefined : `${label} — double-click to rename`}
    role="heading"
    aria-level="3"
    {oncontextmenu}
    ondblclick={rename}
  >
    {#if editing}
      {@render renameField("tabfield")}
    {:else}
      {#if badge}<span class="tabbadge">{badge}</span>{/if}
      <span class="tablabel">{label}</span>
      {@render tools(true)}
    {/if}
  </div>
{:else if part === "line"}
  <div class="header inline">
    <div class="device"><DeviceMenu {target} /></div>
  </div>
{:else}
  <div class="header">
    <div class="namerow" {oncontextmenu} role="presentation">
      {#if badge}<span class="badge">{badge}</span>{/if}
      {#if editing}
        {@render renameField("renamefield")}
      {:else}
        <span class="name" title="{label} — double-click to rename" role="heading" aria-level="3" ondblclick={rename}
          >{label}</span
        >
        {@render tools()}
      {/if}
    </div>
    <div class="device"><DeviceMenu {target} faders /></div>
  </div>
{/if}

<style>
  .header {
    display: flex;
    flex-direction: column;
    gap: 5px;
    min-width: 0;
  }
  /* Mini rows: the title line's header part, the device menu alone, at a
     fixed width so that what follows it lines up from row to row (chapter 50
     §3.4). */
  .header.inline {
    flex-direction: row;
    align-items: center;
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
  /* The tools on a Mini row's tab (chapter 50 §3.4): smaller, 13 px tall, 2 px
     apart, vertically centred in the tab, with the ordinary pointer. */
  .tools.onrow {
    margin-left: 0;
    gap: 2px;
    flex: none;
    cursor: default;
  }
  .onrow .reset {
    height: 13px;
    min-width: 16px;
    padding: 0 3px;
    font-size: 9px;
    box-sizing: border-box;
    cursor: pointer;
  }
  .onrow .minimise {
    width: 13px;
    height: 13px;
    box-sizing: border-box;
    cursor: pointer;
  }
  .onrow .minimise svg {
    width: 9px;
    height: 9px;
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

  /* The Mini row's own tab (chapter 50 §3.4): a small folder tab hanging from
     the card's top edge, square where it hangs and rounded at its foot. */
  .rowtab {
    display: flex;
    align-items: center;
    gap: 4px;
    flex: none;
    align-self: flex-start;
    box-sizing: border-box;
    height: var(--row-name-tab-h);
    min-width: 24px;
    max-width: var(--row-tab-max-w);
    padding: 0 6px;
    background: var(--bg-3);
    border: 1px solid var(--border-0);
    border-top: none;
    border-radius: 0 0 4px 4px;
    font-size: 10px;
    line-height: 11px;
    white-space: nowrap;
    /* The name ellipsises itself; the rename field may cover the foot border. */
    overflow: visible;
  }
  .rowtab.editing {
    padding: 0;
    /* The field is the full 132 px wide; the tab's side borders add to it. */
    max-width: none;
  }
  .tabbadge {
    flex: none;
    font-family: var(--mono);
    font-weight: 600;
    font-size: 9px;
    letter-spacing: 0.08em;
    color: var(--accent);
  }
  .tablabel {
    flex: 0 1 auto;
    min-width: 0;
    font-size: 10px;
    font-weight: 600;
    line-height: 11px;
    color: var(--text-1);
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .tabfield {
    flex: none;
    align-self: flex-start;
    box-sizing: border-box;
    width: var(--row-head-w);
    height: var(--row-name-tab-h);
    padding: 0 4px;
    font-size: 10px;
    font-weight: 600;
    line-height: 10px;
    color: var(--text-1);
    background: var(--bg-1);
    border: 1px solid var(--accent);
    border-radius: 2px;
    outline: none;
  }
</style>
