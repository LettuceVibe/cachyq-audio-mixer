/** The top bar's own move request and its retries (chapter 50 §5.13; P-15 (3)). */
import { describe, expect, it, vi } from "vitest";
import { DragStarter, MAX_RETRIES } from "./dragStart";

function setup() {
  const request = vi.fn();
  return { d: new DragStarter(request), request };
}

describe("DragStarter", () => {
  it("sends one request at the press", () => {
    const { d, request } = setup();
    d.press();
    expect(request).toHaveBeenCalledTimes(1);
    expect(d.held).toBe(true);
  });

  it("asks again at each of the first two movements of a held press, and at no later one", () => {
    const { d, request } = setup();
    d.press();
    d.move(1);
    expect(request).toHaveBeenCalledTimes(2);
    d.move(1);
    expect(request).toHaveBeenCalledTimes(3);
    for (let i = 0; i < 10; i++) d.move(1);
    expect(request).toHaveBeenCalledTimes(1 + MAX_RETRIES);
  });

  it("never retries once the button is up, however the release was noticed", () => {
    const a = setup();
    a.d.press();
    a.d.move(0); // an event with the left button no longer down
    a.d.move(1);
    expect(a.request).toHaveBeenCalledTimes(1);

    const b = setup();
    b.d.press();
    b.d.end(); // pointerup / cancel / blur
    b.d.move(1);
    expect(b.request).toHaveBeenCalledTimes(1);
    expect(b.d.held).toBe(false);
  });

  it("does nothing for pointer events with no press", () => {
    const { d, request } = setup();
    d.move(1);
    expect(request).not.toHaveBeenCalled();
  });

  it("treats a new press as a new start, with its own retries", () => {
    const { d, request } = setup();
    d.press();
    d.end();
    d.press();
    expect(request).toHaveBeenCalledTimes(2);
    d.move(1);
    d.move(1);
    d.move(1);
    expect(request).toHaveBeenCalledTimes(2 + MAX_RETRIES);
  });
});
