<script lang="ts">
  /** A stack of horizontal faders with their meters as tracks (chapter 50
   *  §3.2, §3.4): the strip's own, then one per app on a mini strip. It is
   *  the column's fader zone; the `data-faders` marker is not here but on the
   *  device menu (full layout) or the row body (Mini rows). */
  import { mixer, stripNode } from "../lib/state/mixer.svelte";
  import { formatGain } from "../lib/utils/fader";
  import type { Target } from "../lib/types";
  import Fader from "./Fader.svelte";

  interface Props {
    target: Target;
    /** "MAIN" on mini strips, "GAIN" otherwise. */
    title: string;
    gainDb: number;
    meterKey: string;
    /** Show a fader per app sent to this strip. */
    apps?: boolean;
  }
  let { target, title, gainDb, meterKey, apps = false }: Props = $props();

  const stripId = $derived("strip" in target ? target.strip : null);
  const appList = $derived(
    apps && stripId !== null ? mixer.apps.filter((a) => a.playbackTarget === stripNode(stripId)) : [],
  );
  const appGain = (id: string) => (stripId === null ? 0 : (mixer.strip(stripId)?.appGains[id] ?? 0));
</script>

<div class="stack">
  <div class="labelrow"><span class="what">{title}</span><span class="val">{formatGain(gainDb)}</span></div>
  <Fader
    horizontal
    value={gainDb}
    {meterKey}
    onchange={(db) => mixer.setGain(target, db)}
    oncommit={() => mixer.endGainDrag(target)}
  />
  {#if stripId !== null}
    {#each appList as app (app.id)}
      <div class="labelrow app">
        <span class="what">{app.label}</span><span class="val">{formatGain(appGain(app.id))}</span>
      </div>
      <Fader
        horizontal
        label="{app.label} volume"
        value={appGain(app.id)}
        meterKey="a:{stripId}:{app.id}"
        onchange={(db) => mixer.setAppGain(stripId, app.id, db)}
        oncommit={() => mixer.endAppGainDrag(stripId, app.id)}
      />
    {/each}
  {/if}
</div>

<style>
  .stack {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
  }
  .labelrow {
    display: flex;
    align-items: baseline;
    gap: 4px;
    font-family: var(--mono);
    font-weight: 500;
    font-size: 9px;
    letter-spacing: 0.04em;
    color: var(--text-2);
    line-height: 1.2;
  }
  .labelrow.app {
    margin-top: 4px;
  }
  .what {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .val {
    flex: none;
    color: var(--text-1);
  }
</style>
