<script lang="ts">
  /** The floating panels' common frame (chapter 50 §4.11): a scrim that
   *  closes on a click on itself, a panel with a header (title, strip name,
   *  the caller's plates, close). Escape closes unless `escape` says the key
   *  was used for something else. */
  import type { Snippet } from "svelte";

  interface Props {
    title: string;
    name?: string;
    width: number;
    onclose: () => void;
    plates?: Snippet;
    /** Shown right after the title (the Easy route switch). */
    afterTitle?: Snippet;
    children: Snippet;
    /** Listen to keys in the capture phase (the EQ panel, so it sees Escape
     *  before its presets menu does). */
    capture?: boolean;
    /** Return true when Escape was handled (a sub-menu closed). */
    escape?: () => boolean;
  }
  let { title, name, width, onclose, plates, afterTitle, children, capture = false, escape }: Props = $props();

  function onkey(e: KeyboardEvent) {
    if (e.key !== "Escape") return;
    if (escape?.()) {
      e.stopPropagation();
      return;
    }
    onclose();
  }
</script>

<svelte:window onkeydown={(e) => !capture && onkey(e)} onkeydowncapture={(e) => capture && onkey(e)} />

<div class="scrim" role="presentation" onclick={(e) => e.target === e.currentTarget && onclose()}>
  <div class="panel" style:width="{width}px" role="dialog" aria-label={name ? `${title} ${name}` : title}>
    <header>
      <div class="title">{title}{#if name}<span class="stripname">{name}</span>{/if}{@render afterTitle?.()}</div>
      {@render plates?.()}
      <button class="closebtn" title="Close" aria-label="Close" onclick={onclose}>
        <svg viewBox="0 0 11 11" width="11" height="11" aria-hidden="true"
          ><path d="M1.5 1.5l8 8M9.5 1.5l-8 8" stroke="currentColor" stroke-width="1.25" /></svg
        >
      </button>
    </header>
    {@render children()}
  </div>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 40;
    display: flex;
    align-items: center;
    justify-content: center;
    background: var(--scrim);
  }
  .panel {
    display: flex;
    flex-direction: column;
    gap: 10px;
    max-width: calc(100% - 16px);
    padding: 12px;
    background: var(--bg-2);
    border: 1px solid var(--border-1);
    border-radius: 6px;
    box-shadow:
      inset 0 1px 0 var(--hl-top),
      var(--float-shadow);
  }
  header {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .title {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 12px;
    font-weight: 600;
    letter-spacing: 0.08em;
  }
  .stripname {
    margin-left: 6px;
    font-weight: 500;
    color: var(--text-2);
    letter-spacing: 0;
  }
  header :global(.plate) {
    height: 22px;
    padding: 0 10px;
  }
</style>
