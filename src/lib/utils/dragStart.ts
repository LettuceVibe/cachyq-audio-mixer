/** Starting the window move from the top bar, the page's own request: the
 *  fallback of the shell's press handler (chapter 50 §5.13; chapter 30 §7.15).
 *
 *  A press asks the compositor for an interactive move through the shell
 *  (page → IPC → main loop → `begin_move_drag`). That request is a single
 *  message with no answer: when it is not honoured (it landed after the
 *  compositor stopped accepting the press's serial, or the main loop was busy
 *  while the pointer was moving) nothing happens, and nothing tells the page.
 *  What the page can see is that it keeps getting pointer events with the left
 *  button down: after a move has started the compositor owns the pointer and
 *  the page gets none. So while the press is held, each pointer movement is
 *  taken as "no move has started" and the request is sent again, at most
 *  `MAX_RETRIES` more times (three requests in all). A press that is released
 *  first never sends more than it already has, and a request that was
 *  honoured never sees a retry because no movement reaches the page.
 *
 *  Pure apart from the injected request, so the logic can be tested without a
 *  window. */

/** Requests beyond the first, per press. */
export const MAX_RETRIES = 2;

export class DragStarter {
  #held = false;
  #retries = 0;

  constructor(private readonly request: () => void) {}

  /** Whether a press is being tracked (for the owner to attach move/up listeners). */
  get held(): boolean {
    return this.#held;
  }

  /** A left press on the bare bar: send the request now. */
  press(): void {
    this.#held = true;
    this.#retries = 0;
    this.request();
  }

  /** A pointer event while the press may still be held; `buttons` is the event's button mask. */
  move(buttons: number): void {
    if (!this.#held) return;
    if (!(buttons & 1)) {
      this.end();
      return;
    }
    if (this.#retries >= MAX_RETRIES) return;
    this.#retries++;
    this.request();
  }

  /** The button was released, the press was cancelled or the window lost focus. */
  end(): void {
    this.#held = false;
  }
}
