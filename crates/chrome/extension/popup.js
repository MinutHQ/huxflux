// Shows who works in this browser, and lets the user stop them or take over.

const STATES = {
  off: 'Not connected yet. In the Huxflux app, connect Chrome on this computer.',
  connecting: 'Huxflux is not running on this computer.',
  code_needed: 'In the Huxflux app, connect Chrome on this computer. Then enter its code here.',
  not_installed: 'Huxflux is not set up for this browser. In its app, connect Chrome on this computer.',
  connected: 'Connected. Workers can only see and use the tabs that they opened.',
}

const find = (id) => document.getElementById(id)
const ask = (what, more) => chrome.runtime.sendMessage({ ask: what, ...more })

function button(text, what, worker) {
  const made = document.createElement('button')
  made.textContent = text
  made.addEventListener('click', async () => {
    await ask(what, { worker })
    show()
  })
  return made
}

function line({ id, name, isTaken, isStopped }) {
  const made = document.createElement('li')
  const text = document.createElement('p')
  const doing = isStopped ? 'is stopped.' : isTaken ? 'waits while you use its tab.' : 'uses a tab.'
  // Never as HTML, because an agent can choose its name.
  text.textContent = `${name} ${doing}`
  made.append(text)
  if (isStopped) made.append(button('Allow again', 'resume', id))
  else made.append(button(isTaken ? 'Hand back' : 'Take over', isTaken ? 'leave' : 'take', id), button('Stop', 'stop', id))
  return made
}

let shown = null

async function show() {
  const now = await ask('state')
  // Only on a change, so that a button doesn't vanish under the pointer.
  if (!now || JSON.stringify(now) === shown) return
  shown = JSON.stringify(now)
  find('state').textContent = STATES[now.state]
  find('pair').hidden = now.state === 'connected'
  find('workers').replaceChildren(...now.workers.map(line))
}

find('pair').addEventListener('submit', async (event) => {
  event.preventDefault()
  await ask('pair', { code: find('code').value })
  find('code').value = ''
  show()
})

ask('connect').then(show)
setInterval(show, 500)
