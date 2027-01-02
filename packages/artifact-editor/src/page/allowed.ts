/** What the other side takes in a page, as in `crates/documents/src/page_tag.rs`. Anything else would end the editing. */

const LARGEST_ATTRIBUTE = 2 * 1024 * 1024
const PLAIN = /^[a-z0-9 #%.,()\-+/]{1,100}$/i

/** A plain value: nothing that loads something, and nothing that ends it. */
export const canStyle = (value: string): boolean => PLAIN.test(value) && !/url/i.test(value)

/** Of a picture or a description, whose letters are safe already. */
export function fitsAttribute(value: string): boolean {
  // No letter takes more than three bytes for each unit, so most are known without counting.
  return value.length * 3 <= LARGEST_ATTRIBUTE || new TextEncoder().encode(value).length <= LARGEST_ATTRIBUTE
}
