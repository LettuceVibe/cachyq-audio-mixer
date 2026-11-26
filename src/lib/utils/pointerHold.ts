/** Holds the pointer still while a knob is turned (the Pointer Lock API): the
 *  browser hides the cursor and reports only how far the mouse moved, so a long
 *  turn never runs into a screen edge and the cursor is where it was afterwards.
 *
 *  The lock is requested on press and arrives later, so three things need care:
 *  a click that is over before the lock is granted must not leave the pointer
 *  locked (the late grant is undone), a refusal must leave the drag working with
 *  an ordinary cursor, and losing the lock mid-drag (Esc, alt-tab) is reported.
 */
export interface PointerHold {
  /** The pointer is locked on the element right now. */
  active(): boolean;
  /** End the hold. Safe to call at any time, any number of times. */
  release(): void;
}

/** The slice of an element the hold needs (kept narrow so it can be faked in tests). */
export interface Lockable {
  ownerDocument: Pick<Document, "addEventListener" | "removeEventListener" | "exitPointerLock"> & {
    pointerLockElement: Element | null;
  };
  requestPointerLock?: (options?: { unadjustedMovement?: boolean }) => unknown;
}

export function holdPointer(
  el: Lockable,
  onLost: () => void,
  /** The lock arrived; `raw` says it reads the mouse's raw movement (so the cursor itself may be pinned). */
  onLocked?: (raw: boolean) => void,
  /** Ask for raw movement first (Windows only; other platforms get the ordinary lock). */
  rawFirst = false,
): PointerHold {
  const doc = el.ownerDocument;
  const locked = () => doc.pointerLockElement === (el as unknown as Element);
  /** A request is in flight: the grant (or refusal) has not arrived yet. */
  let pending = false;
  /** The lock was held at some point. */
  let held = false;
  let released = false;
  /** The lock in flight asked for raw movement. */
  let raw = false;

  const stop = () => {
    doc.removeEventListener("pointerlockchange", changed);
    doc.removeEventListener("pointerlockerror", failed);
  };
  function changed() {
    pending = false;
    if (locked()) {
      // Granted after the drag was already over: undo it. The change event
      // this causes finds the pointer free and cleans up.
      if (released) doc.exitPointerLock();
      else {
        held = true;
        onLocked?.(raw);
      }
      return;
    }
    if (held && !released) {
      held = false;
      onLost();
    }
    if (released) stop();
  }
  function failed() {
    pending = false;
    if (released) stop();
  }

  doc.addEventListener("pointerlockchange", changed);
  doc.addEventListener("pointerlockerror", failed);
  if (typeof el.requestPointerLock === "function") {
    pending = true;
    const ask = (rawMovement: boolean) => {
      raw = rawMovement;
      try {
        // Chromium answers with a promise that rejects when the request is refused.
        const answer = el.requestPointerLock?.(rawMovement ? { unadjustedMovement: true } : undefined);
        if (answer instanceof Promise)
          answer.catch(() => {
            // Raw movement not offered: an ordinary lock, with a free cursor.
            if (rawMovement && !released) ask(false);
            else pending = false;
          });
      } catch {
        // Unsupported or refused: the drag simply keeps its visible cursor.
        if (rawMovement && !released) ask(false);
        else pending = false;
      }
    };
    ask(rawFirst);
  }

  return {
    active: locked,
    release() {
      released = true;
      if (locked()) doc.exitPointerLock(); // `changed` runs next and stops listening
      else if (!pending) stop(); // else the late grant is undone in `changed`
    },
  };
}
