/** Starting the window move from the top bar (chapter 50 §5.13).
 *
 *  A press asks the compositor for an interactive move through the shell
 *  (page → IPC → main loop → `begin_move_drag`). That request is a single
 *  message with no answer: when it is not honoured (it landed after the
 *  compositor stopped accepting the press's serial, or the main loop was busy
 *  while the pointer was moving) nothing happens, and nothing tells the page.
 *  What the page can see is that it keeps getting pointer events with the left
 *  button down: after a move has started the compositor owns the pointer and
 *  the page gets none. So while the press is held and events keep arriving
 *  after `RETRY_AFTER_MS`, the request is sent again, at most `MAX_RETRIES`
 *  more times. A request that was honoured never sees a retry, and a press
 *  that is released first never sends more than the one request.
 *
 *  Pure apart from the injected clock and request, so the logic can be tested
 *  without a window. */

/** How long after the last request a held press may still be receiving pointer events before it is sent again. */
export const RETRY_AFTER_MS = 80;
/** Requests beyond the first, per press. */
export const MAX_RETRIES = 2;

export class DragStarter {
  #held = false;
  #sentAt = 0;
  #retries = 0;

  constructor(
    private readonly request: () => void,
    private readonly now: () => number = () => performance.now(),
  ) {}

  /** Whether a press is being tracked (for the owner to attach move/up listeners). */
  get held(): boolean {
    return this.#held;
  }

  /** A left press on the bare bar: send the request now. */
  press(): void {
    this.#held = true;
    this.#retries = 0;
    this.#sentAt = this.now();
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
    const t = this.now();
    if (t - this.#sentAt < RETRY_AFTER_MS) return;
    this.#retries++;
    this.#sentAt = t;
    this.request();
  }

  /** The button was released, the press was cancelled or the window lost focus. */
  end(): void {
    this.#held = false;
  }
}
