/** Screen and layout px (chapter 50 §3.5): the UI is scaled by a transform,
 *  so an element's on-screen size differs from its layout size. */

/** On-screen px per layout px of `el` along one axis (1 when unknown). */
export function screenScale(el: HTMLElement, horizontal: boolean): number {
  const r = el.getBoundingClientRect();
  const layout = horizontal ? el.offsetWidth : el.offsetHeight;
  const screen = horizontal ? r.width : r.height;
  return layout > 0 && screen > 0 ? screen / layout : 1;
}

/** Whether a key event comes from a text field (Delete and the like are
 *  then the field's). */
export function inTextField(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return target.isContentEditable || target.tagName === "INPUT" || target.tagName === "TEXTAREA";
}
