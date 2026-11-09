/** The voice-colour pad: a dot on a dark–bright × soft–present plane driving
 *  the gains of EQ slots 4–7 (chapter 40 §7). */
import type { EqBand } from "../types";
import { todo } from "../todo";

export const COLOR_SLOTS = { lowTilt: 4, mud: 5, presence: 6, highTilt: 7 } as const;

export function withVoiceColor(_bands: EqBand[], _x: number, _y: number): EqBand[] {
  return todo("withVoiceColor (chapter 40 §7.2)");
}

export function voiceColorXY(_bands: EqBand[]): { x: number; y: number } {
  return todo("voiceColorXY (chapter 40 §7.3)");
}

export function isNeutralColor(_x: number, _y: number): boolean {
  return todo("isNeutralColor (chapter 40 §7.3)");
}

export function colorReadout(_x: number, _y: number): { tiltDb: number; presenceDb: number } {
  return todo("colorReadout (chapter 40 §7.3)");
}
