// Turns Chrome's accessibility tree into short text, with a number for everything that can be used.

const USABLE = [
  'button', 'checkbox', 'combobox', 'link', 'listbox', 'menuitem', 'menuitemcheckbox', 'menuitemradio', 'option',
  'radio', 'searchbox', 'slider', 'spinbutton', 'switch', 'tab', 'textbox', 'treeitem',
]
const QUIET = ['none', 'generic', 'InlineTextBox', 'RootWebArea', 'MenuListPopup', 'LineBreak', 'ListMarker', 'paragraph', 'LabelText']
const SAID = ['checked', 'disabled', 'expanded', 'level', 'pressed', 'selected']
const NAMES = { StaticText: 'text', Iframe: 'another page inside, which you can only see in a screenshot' }

/** Gives the text, and which element each number stands for. */
export function asText(nodes) {
  const known = new Map(nodes.map((node) => [node.nodeId, node]))
  const lines = []
  const elements = new Map()
  const walk = (node, depth, above) => {
    const role = node.role?.value ?? 'none'
    const name = String(node.name?.value ?? '').replace(/\s+/g, ' ').trim()
    let inside = depth
    let said = above
    if (!node.ignored && !QUIET.includes(role)) {
      const isText = role === 'StaticText'
      // The text of a button is its name already.
      if (!isText || (name && !above.includes(name))) {
        const words = [`- ${NAMES[role] ?? role}`]
        if (name) words.push(JSON.stringify(name))
        for (const { name: property, value } of node.properties ?? []) {
          if (SAID.includes(property) && value.value !== 'false' && value.value !== false) {
            words.push(value.value === true || value.value === 'true' ? `[${property}]` : `[${property}=${value.value}]`)
          }
        }
        if (USABLE.includes(role) && node.backendDOMNodeId) {
          elements.set(elements.size + 1, node.backendDOMNodeId)
          words.push(`[ref=e${elements.size}]`)
        }
        const value = String(node.value?.value ?? '')
        if (value && value !== name) words.push(`: ${JSON.stringify(value)}`)
        lines.push('  '.repeat(depth) + words.join(' '))
        inside = depth + 1
        said = `${name} ${value}`
      }
    }
    for (const child of node.childIds ?? []) if (known.has(child)) walk(known.get(child), inside, said)
  }
  if (nodes[0]) walk(nodes[0], 0, '')
  return { text: lines.join('\n'), elements }
}
