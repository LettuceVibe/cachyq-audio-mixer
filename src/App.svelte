<script lang="ts">
  /** The root (chapter 50 §2; chapter 60 §6.3): the zoom root holding the top
   *  bar, the rack (or "connecting…") and the floating panels; then, in real
   *  window coordinates, the right-click menu and the resize grips. */
  import { onMount } from "svelte";
  import { startMeters } from "./lib/state/meterLoop";
  import { mixer } from "./lib/state/mixer.svelte";
  import { prefs } from "./lib/state/prefs.svelte";
  import { setMeterColumns } from "./lib/state/theme";
  import { ui } from "./lib/state/ui.svelte";
  import { columnKey } from "./lib/utils/looks";
  import { rememberWindowSize } from "./lib/window";
  import ColorsPanel from "./components/ColorsPanel.svelte";
  import ContextMenu from "./components/ContextMenu.svelte";
  import DynamicsPanel from "./components/DynamicsPanel.svelte";
  import EqPanel from "./components/EqPanel.svelte";
  import ResizeHandles from "./components/ResizeHandles.svelte";
  import StripRack from "./components/StripRack.svelte";
  import TopBar from "./components/TopBar.svelte";
  import VoiceColorPanel from "./components/VoiceColorPanel.svelte";

  onMount(() => {
    startMeters(mixer);
    // Preferences and the mixer state load in parallel (chapter 30 §4.4).
    void prefs.init();
    void mixer.start();
    void rememberWindowSize().catch(() => undefined);
  });

  // The theme colours each meter by its column (chapter 60 §6.3 item 3).
  $effect(() => {
    const map = new Map<string, string>();
    for (const s of mixer.strips) map.set(`s:${s.id}`, columnKey("strip", s.label));
    for (const b of mixer.buses) map.set(`b:${b.id}`, columnKey("bus", b.label));
    setMeterColumns(map);
  });

  const status = $derived(
    mixer.reconnecting
      ? "Sound server connection lost · reconnecting"
      : mixer.startRetry
        ? `Sound server not reachable · retry ${mixer.startRetry.retry} of ${mixer.startRetry.of}`
        : null,
  );

  // A panel whose strip went away closes.
  $effect(() => {
    if (ui.eqStrip !== null && !mixer.strip(ui.eqStrip)) ui.eqStrip = null;
    if (ui.dynStrip !== null && !mixer.strip(ui.dynStrip)) ui.dynStrip = null;
    if (ui.colorStrip !== null && !mixer.strip(ui.colorStrip)) ui.colorStrip = null;
  });
</script>

<div class="zoomroot">
  <div class="appcol">
    <TopBar />
    {#if mixer.connected}
      <StripRack />
    {:else}
      <div class="connecting">
        <div>connecting…</div>
        {#if status}<div class="status">{status}</div>{/if}
      </div>
    {/if}
  </div>
  {#if ui.eqStrip !== null}<EqPanel strip={ui.eqStrip} />{/if}
  {#if ui.dynStrip !== null}<DynamicsPanel strip={ui.dynStrip} />{/if}
  {#if ui.colorStrip !== null}<VoiceColorPanel strip={ui.colorStrip} />{/if}
  {#if ui.colorsOpen}<ColorsPanel />{/if}
</div>
<ContextMenu />
<ResizeHandles />

<style>
  .zoomroot {
    position: fixed;
    left: 0;
    top: 0;
    width: calc(100vw / var(--ui-zoom, 1));
    height: calc(100vh / var(--ui-zoom, 1));
    transform: scale(var(--ui-zoom, 1));
    transform-origin: 0 0;
  }
  .appcol {
    display: flex;
    flex-direction: column;
    width: 100%;
    height: 100%;
  }
  .connecting {
    flex: 1 1 auto;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 6px;
    background: var(--bg-1);
    font-family: var(--mono);
    font-weight: 500;
    font-size: 11px;
    letter-spacing: 0.08em;
    color: var(--text-3);
  }
  .status {
    font-size: 9px;
    letter-spacing: 0.04em;
  }
</style>
