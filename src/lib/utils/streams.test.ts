import { describe, expect, it } from "vitest";
import { appMenu } from "./streams";
import type { AvailableApp } from "../types";

const app = (id: string, over: Partial<AvailableApp> = {}): AvailableApp => ({
  id,
  label: id[0]!.toUpperCase() + id.slice(1),
  playing: false,
  recording: false,
  playbackTarget: null,
  recordTarget: null,
  ...over,
});

describe("appMenu", () => {
  const apps = [
    app("brave", { playbackTarget: "cachyq.strip.2" }),
    app("discord", { playing: true, recording: true, playbackTarget: "cachyq.strip.3", recordTarget: "cachyq.bus.b1" }),
    app("steam"),
  ];

  it("lists every open app, noting the ones using audio right now", () => {
    const { options } = appMenu(apps, "playback", "cachyq.strip.2");
    expect(options.map((o) => o.label)).toEqual(["Brave", "Discord", "Steam"]);
    expect(options.map((o) => o.note)).toEqual([undefined, "playing", undefined]);
  });

  it("ticks and names the apps routed to this node", () => {
    expect(appMenu(apps, "playback", "cachyq.strip.2")).toMatchObject({ selected: ["brave"], display: "Brave" });
    expect(appMenu(apps, "playback", "cachyq.strip.9")).toMatchObject({ selected: [], display: "no apps" });
  });

  /// Playback and recording are separate routes: Discord can play into one
  /// strip while recording from a bus.
  it("reads the record side for a B bus", () => {
    const menu = appMenu(apps, "record", "cachyq.bus.b1");
    expect(menu.selected).toEqual(["discord"]);
    expect(menu.options.map((o) => o.note)).toEqual([undefined, "recording", undefined]);
  });

  it("leaves quiet apps out of the playback list, ticked or not, and keeps them for recording", () => {
    const quiet = ["brave", "steam"];
    const menu = appMenu(apps, "playback", "cachyq.strip.2", quiet);
    expect(menu.options.map((o) => o.label)).toEqual(["Discord"]);
    expect(menu).toMatchObject({ selected: [], display: "no apps" });
    expect(appMenu(apps, "record", "cachyq.bus.b1", quiet).options).toHaveLength(3);
  });

  it("keeps a quiet ticked app while it has a stream open, on its own strip only", () => {
    const quiet = ["brave", "discord", "steam"];
    expect(appMenu(apps, "playback", "cachyq.strip.3", quiet)).toMatchObject({
      options: [{ value: "discord", note: "playing" }],
      selected: ["discord"],
      display: "Discord",
    });
    expect(appMenu(apps, "playback", "cachyq.strip.2", quiet)).toMatchObject({ options: [], selected: [], display: "no apps" });
  });

  it("on a mini strip keeps quiet ticked apps listed, ticked and named, with no note", () => {
    const quiet = ["brave", "steam"];
    const menu = appMenu(apps, "playback", "cachyq.strip.2", quiet, true);
    expect(menu.options.map((o) => o.label)).toEqual(["Brave", "Discord"]);
    expect(menu.options.map((o) => o.note)).toEqual([undefined, "playing"]);
    expect(menu).toMatchObject({ selected: ["brave"], display: "Brave" });
    expect(appMenu(apps, "playback", "cachyq.strip.3", quiet, true)).toMatchObject({ selected: ["discord"], display: "Discord" });
  });
});
