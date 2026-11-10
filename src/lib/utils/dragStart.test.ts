/** The top bar's move request and its retry (chapter 50 §5.13). */
import { describe, expect, it, vi } from "vitest";
import { DragStarter, MAX_RETRIES, RETRY_AFTER_MS } from "./dragStart";

function setup() {
  let t = 1000;
  const request = vi.fn();
  const d = new DragStarter(request, () => t);
  return { d, request, at: (ms: number) => (t = ms) , advance: (ms: number) => (t += ms) };
}

describe("DragStarter", () => {
  it("sends one request at the press and no more while the pointer events come at once", () => {
    const { d, request, advance } = setup();
    d.press();
    expect(request).toHaveBeenCalledTimes(1);
    for (let i = 0; i < 10; i++) {
      advance(5);
      d.move(1);
    }
    expect(request).toHaveBeenCalledTimes(1);
  });

  it("asks again when the held press is still getting events after the delay (the first request was not honoured)", () => {
    const { d, request, advance } = setup();
    d.press();
    advance(RETRY_AFTER_MS);
    d.move(1);
    expect(request).toHaveBeenCalledTimes(2);
    advance(10);
    d.move(1);
    expect(request).toHaveBeenCalledTimes(2);
    advance(RETRY_AFTER_MS);
    d.move(1);
    expect(request).toHaveBeenCalledTimes(3);
  });

  it("stops after MAX_RETRIES", () => {
    const { d, request, advance } = setup();
    d.press();
    for (let i = 0; i < 10; i++) {
      advance(RETRY_AFTER_MS);
      d.move(1);
    }
    expect(request).toHaveBeenCalledTimes(1 + MAX_RETRIES);
  });

  it("never retries once the button is up, however the release was noticed", () => {
    const a = setup();
    a.d.press();
    a.advance(RETRY_AFTER_MS * 2);
    a.d.move(0); // an event with the left button no longer down
    a.d.move(1);
    expect(a.request).toHaveBeenCalledTimes(1);

    const b = setup();
    b.d.press();
    b.d.end(); // pointerup / cancel / blur
    b.advance(RETRY_AFTER_MS * 2);
    b.d.move(1);
    expect(b.request).toHaveBeenCalledTimes(1);
    expect(b.d.held).toBe(false);
  });

  it("does nothing for pointer events with no press", () => {
    const { d, request, advance } = setup();
    advance(10_000);
    d.move(1);
    expect(request).not.toHaveBeenCalled();
  });

  it("treats a new press as a new start, with its own retries", () => {
    const { d, request, advance } = setup();
    d.press();
    d.end();
    advance(5);
    d.press();
    expect(request).toHaveBeenCalledTimes(2);
    advance(RETRY_AFTER_MS);
    d.move(1);
    expect(request).toHaveBeenCalledTimes(3);
  });
});
