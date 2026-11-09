<script lang="ts">
  /** A minimized column: only its name, in the folder-tab style of the section
   *  headings in Mini mode. A click (or Enter / Space) brings the column back;
   *  it is dragged like any column, and — having no faders — from anywhere on it.
   *  It stands on end in the full layout and is a thin row in Mini mode.
   *
   *  The strip behind it carries on exactly as before: this is only how it is
   *  drawn. It keeps the `strip` class so the rack lays it out, measures it and
   *  reorders it like the columns around it. */
  import { mixer } from "../lib/state/mixer.svelte";
  import { openMenu } from "../lib/state/ui.svelte";

  interface Props {
    label: string;
    /** A bus's id (A1, B2…), shown before its name. */
    badge?: string;
    offline?: boolean;
    onrestore: () => void;
  }
  let { label, badge, offline = false, onrestore }: Props = $props();

  function onkeydown(e: KeyboardEvent) {
    if (e.key !== "Enter" && e.key !== " ") return;
    e.preventDefault();
    onrestore();
  }
</script>

<div
  class="strip folded"
  class:row={mixer.miniMode}
  class:offline
  role="button"
  tabindex="0"
  title={`${label} — click to bring it back`}
  aria-label={`Restore ${label}`}
  onclick={onrestore}
  {onkeydown}
  oncontextmenu={(e) => openMenu(e, [{ label: "Restore", action: onrestore }], label)}
>
  {#if badge}<span class="badge">{badge}</span>{/if}
  <span class="name">{label}</span>
</div>

<style>
  /* Full layout: a thin card the height of the row, the name standing on end
     (reading downwards, so a long one is cut at its end). */
  .folded {
    flex: 0 0 var(--fold-w);
    width: var(--fold-w);
    min-width: var(--fold-w);
    /* Room for a few letters even in a short window. */
    min-height: 64px;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 5px;
    padding: 8px 0;
    background: var(--bg-3);
    border: 1px solid var(--border-0);
    border-radius: 4px;
    box-shadow: inset 0 1px 0 var(--hl-top);
    color: var(--text-2);
    cursor: pointer;
    overflow: hidden;
    user-select: none;
  }
  .folded:hover {
    background: var(--bg-4);
    color: var(--text-1);
  }
  .folded:focus-visible {
    outline: 1px solid var(--accent);
    outline-offset: -1px;
  }
  .folded.offline {
    opacity: 0.45;
  }
  .badge {
    flex: none;
    font: 600 10px var(--mono);
    letter-spacing: 0.04em;
    color: var(--accent);
  }
  /* The same lettering as the Mini mode section tabs. */
  .name {
    min-height: 0;
    writing-mode: vertical-rl;
    font-size: 9px;
    font-weight: 600;
    letter-spacing: 0.12em;
    text-transform: uppercase;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  /* Mini mode: a thin row with the name at its left, like a folder tab. */
  .folded.row {
    flex: 0 0 var(--fold-h);
    width: auto;
    min-width: 0;
    min-height: 0;
    height: var(--fold-h);
    flex-direction: row;
    justify-content: flex-start;
    gap: 8px;
    padding: 0 10px;
  }
  .folded.row .name {
    writing-mode: horizontal-tb;
    min-width: 0;
  }
</style>
