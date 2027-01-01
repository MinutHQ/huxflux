// The keys that a worker can press. Those that copy and paste are missing, because the clipboard is the user's.

const NAMED = {
  Enter: [13, '\r'],
  Tab: [9],
  Escape: [27],
  Backspace: [8],
  Delete: [46],
  Space: [32, ' '],
  ArrowLeft: [37],
  ArrowUp: [38],
  ArrowRight: [39],
  ArrowDown: [40],
  PageUp: [33],
  PageDown: [34],
  End: [35],
  Home: [36],
}
const WITH = { Alt: 1, Control: 2, Meta: 4, Shift: 8 }

/** What Chrome has to be told, or nothing if it isn't allowed. */
export function keyOf(name) {
  const words = name.split('+')
  const key = words.pop()
  if (!key || words.some((word) => !Object.hasOwn(WITH, word))) return null
  const modifiers = words.reduce((sum, word) => sum | WITH[word], 0)
  const isPlain = (modifiers & ~WITH.Shift) === 0
  if (Object.hasOwn(NAMED, key)) {
    const [windowsVirtualKeyCode, text] = NAMED[key]
    return { key: key === 'Space' ? ' ' : key, code: key, windowsVirtualKeyCode, modifiers, ...(isPlain && text && { text }) }
  }
  if (key.length !== 1 || !/[a-z0-9]/i.test(key)) return null
  const isAll = key.toLowerCase() === 'a' && (modifiers === WITH.Control || modifiers === WITH.Meta)
  if (!isPlain && !isAll) return null
  const code = /[0-9]/.test(key) ? `Digit${key}` : `Key${key.toUpperCase()}`
  const pressed = { key, code, windowsVirtualKeyCode: key.toUpperCase().charCodeAt(0), modifiers }
  return isAll ? { ...pressed, commands: ['selectAll'] } : { ...pressed, text: key }
}
