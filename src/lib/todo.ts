/** Marks interface code that build step B4 still has to write. Throws, so a
 *  test that reaches it fails with "not implemented" rather than a wrong value. */
export function todo(what: string): never {
  throw new Error(`not implemented: ${what}`);
}
