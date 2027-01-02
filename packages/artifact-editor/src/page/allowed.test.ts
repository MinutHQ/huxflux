import { expect, test } from "vitest"

import { canStyle, fitsAttribute } from "./allowed.ts"

test("a style is refused as the other side does it", () => {
  for (const value of ["#ff0000", "rgb(1, 2, 3)", "calc(50% + 1rem)", "-4px", "1 / 2", "a".repeat(100)]) expect(canStyle(value), value).toBe(true)
  for (const value of ["", "calc(infinity * 1px)", "red; position: fixed", "red}", "URL(x)", "\\75rl(x)", "rot\u00e9", "red\n", "a".repeat(101)]) expect(canStyle(value), value).toBe(false)
})

test("an attribute has as many bytes as the other side takes", () => {
  const most = 2 * 1024 * 1024
  expect([fitsAttribute("a".repeat(most)), fitsAttribute("a".repeat(most + 1))]).toEqual([true, false])
  expect([fitsAttribute("\u20ac".repeat(most / 3)), fitsAttribute("\u20ac".repeat(most / 3 + 1))]).toEqual([true, false])
})
