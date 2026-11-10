/** Where the window-move handle is (chapter 50 §5.13): the top bar's bare
 *  surface. Pure DOM questions, so the component's logic can be tested. */

/** What is a control for this purpose: a button, input, select, textarea or
 *  link, an element with the role button, slider, menuitem, listbox or menu,
 *  a contenteditable element, or anything marked `data-no-drag`. */
export const CONTROL_SELECTOR = [
  "button",
  "input",
  "select",
  "textarea",
  "a",
  '[role="button"]',
  '[role="slider"]',
  '[role="menuitem"]',
  '[role="listbox"]',
  '[role="menu"]',
  '[contenteditable]:not([contenteditable="false"])',
  "[data-no-drag]",
].join(", ");

/** What a pop menu or a floating panel puts in the page while it is open. */
export const OVERLAY_SELECTOR = '[role="menu"], [role="listbox"], [role="dialog"]';

/** Whether the element under the pointer is on the bar's bare surface: inside
 *  the bar, and neither it nor any element between it and the bar is a control
 *  or marked `data-no-drag`. */
export function onBareBar(target: EventTarget | null, bar: Element | null | undefined): boolean {
  if (!bar || !(target instanceof Element) || !bar.contains(target)) return false;
  const control = target.closest(CONTROL_SELECTOR);
  return !(control && control !== bar && bar.contains(control));
}

/** Whether a node that was just added to the page is, or holds, a pop menu. */
export function bringsOverlay(node: Node): boolean {
  return node instanceof Element && (node.matches(OVERLAY_SELECTOR) || node.querySelector(OVERLAY_SELECTOR) !== null);
}
