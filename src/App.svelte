<script lang="ts">
  /** The root (chapter 50 §2; chapter 60 §6.3): the frame's mixer layer holds
   *  the zoom root (the top bar, the rack or "connecting…", and the floating
   *  panels) and, in real window coordinates, the right-click menu; the margin
   *  dead zone and the resize grips lie outside it. */
  import { onMount } from "svelte";
  import { startMeters } from "./lib/state/meterLoop";
  import { mixer } from "./lib/state/mixer.svelte";
  import { watchGames } from "./lib/state/eqLibrary.svelte";
  import { prefs } from "./lib/state/prefs.svelte";
  import { setMeterColumns } from "./lib/state/theme";
  import { ui } from "./lib/state/ui.svelte";
  import { columnKey } from "./lib/utils/looks";
  import { applyMinSize, rememberWindowSize } from "./lib/window";
  import ColorsPanel from "./components/ColorsPanel.svelte";
  import ContextMenu from "./components/ContextMenu.svelte";
  import DynamicsPanel from "./components/DynamicsPanel.svelte";
  import EqPanel from "./components/EqPanel.svelte";
  import Frame from "./components/Frame.svelte";
  import EasyRoute from "./components/EasyRoute.svelte";
  import KeyBinds from "./components/KeyBinds.svelte";
  import StripRack from "./components/StripRack.svelte";
  import { startHotkeys } from "./lib/state/hotkeys";
  import { watchTray } from "./lib/state/tray.svelte";
  import TopBar from "./components/TopBar.svelte";
  import VoiceColorPanel from "./components/VoiceColorPanel.svelte";

  onMount(() => {
    startMeters(mixer);
    // Preferences and the mixer state load in parallel (chapter 30 §4.4).
    void prefs.init();
    void mixer.start();
    void rememberWindowSize().catch(() => undefined);
    // Whether there is a tray icon (chapter 30 §7.4).
    const stopTray = watchTray();
    // The MUTE and SOLO keys bound in Easy route.
    const stopKeys = startHotkeys();
    return () => {
      stopTray();
      stopKeys();
    };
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

  // Mini mode has a taller window minimum (lib/window.ts).
  $effect(() => {
    const mini = mixer.connected && mixer.miniMode;
    void applyMinSize(mini).catch(() => undefined);
  });

  // A game that starts playing gets its GAMES preset (when switched on).
  $effect(() => watchGames());

  // A panel whose strip went away closes.
  $effect(() => {
    if (ui.eqStrip !== null && !mixer.strip(ui.eqStrip)) ui.eqStrip = null;
    if (ui.dynStrip !== null && !mixer.strip(ui.dynStrip)) ui.dynStrip = null;
    if (ui.colorStrip !== null && !mixer.strip(ui.colorStrip)) ui.colorStrip = null;
  });
</script>

<Frame>
  {#snippet zoom()}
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
    {#if ui.easyRouteOpen && mixer.connected}<EasyRoute />{/if}
    {#if ui.keyBindsOpen && mixer.connected}<KeyBinds />{/if}
  {/snippet}
  {#snippet layer()}
    <ContextMenu />
  {/snippet}
</Frame>

<style>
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
