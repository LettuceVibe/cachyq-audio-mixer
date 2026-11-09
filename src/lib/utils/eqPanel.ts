/** The EQ panel's editing rules (chapter 40 §3.2, §11.3; chapter 10 rules
 *  tested as group P). Pure: every function returns new values. */
import type { EqBand, EqParams, EqPreset } from "../types";
import { todo } from "../todo";

/** Q after one wheel notch over a handle. */
export function wheelQ(_q: number, _up: boolean): number {
  return todo("wheelQ (chapter 40 §11.3)");
}

/** A frequency as the panel prints it: `400`, `2.5k`, `10k`. */
export function freqText(_f: number): string {
  return todo("freqText (chapter 40 §11.3)");
}

/** The two lines of a band chip. */
export function bandChip(_band: EqBand): { kind: string; detail: string } {
  return todo("bandChip (chapter 40 §11.3)");
}

/** Where a fixed band (slot 0–3) may be dragged: [low, high] in Hz. */
export function fixedBandRange(_bands: EqBand[], _slot: number): [number, number] {
  return todo("fixedBandRange (chapter 40 §11.3)");
}

/** The stored frequency for a drag of a band to `f` Hz. */
export function dragFrequency(_bands: EqBand[], _slot: number, _f: number): number {
  return todo("dragFrequency (chapter 40 §11.3)");
}

/** Opening the panel: fixed bands re-sorted by frequency when out of order. */
export function sortFixedBands(_bands: EqBand[]): EqBand[] {
  return todo("sortFixedBands (chapter 40 §11.3)");
}

/** A handle dragged to (f, gain). Switches the EQ on. */
export function dragBand(_eq: EqParams, _slot: number, _f: number, _gainDb: number): EqParams {
  return todo("dragBand (chapter 40 §3.2)");
}

/** One wheel notch over a handle. Switches the EQ on. */
export function wheelBand(_eq: EqParams, _slot: number, _up: boolean): EqParams {
  return todo("wheelBand (chapter 40 §3.2)");
}

/** Double-click on a handle: gain 0 dB. Switches the EQ on. */
export function zeroBandGain(_eq: EqParams, _slot: number): EqParams {
  return todo("zeroBandGain (chapter 40 §3.2)");
}

/** + BAND. Leaves the on/off state as it is; null when the panel is full. */
export function addBand(_eq: EqParams): EqParams | null {
  return todo("addBand (chapter 40 §4.4)");
}

/** Removes an extra band. Leaves the on/off state as it is. */
export function removeBand(_eq: EqParams, _slot: number): EqParams {
  return todo("removeBand (chapter 40 §4.4)");
}

/** RESET: fixed bands to their defaults, extras removed, slots 4–7 and the
 *  on/off state kept. */
export function resetAllBands(_eq: EqParams): EqParams {
  return todo("resetAllBands (chapter 40 §11.3)");
}

/** The Delete key: removes the selected extra band and selects the one
 *  before it; does nothing while a text field has focus or for a fixed band. */
export function deleteSelected(
  _eq: EqParams,
  _selected: number | null,
  _typing: boolean,
): { eq: EqParams; selected: number | null } {
  return todo("deleteSelected (chapter 40 §11.3)");
}

/** Whether + BAND is offered. */
export function canAddBand(_bands: EqBand[]): boolean {
  return todo("canAddBand (chapter 40 §4.4)");
}

/** The preset save button's caption for the typed name. */
export function presetSaveLabel(_name: string, _presets: EqPreset[]): "SAVE" | "REPLACE" {
  return todo("presetSaveLabel (chapter 10)");
}
