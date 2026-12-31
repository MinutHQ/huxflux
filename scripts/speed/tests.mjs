// What is measured. Each test starts a server, uses it, stops it and returns numbers.

import { rmSync, writeFileSync, readFileSync } from "node:fs"
import { join } from "node:path"
import {
  machineTime, middle, memory, now, ownMemory, pause, percentile, processorTime, running, sumOfTimes, threadTimes, until, watchMemory,
} from "./system.mjs"

const MARK = /\[([pre])(\d+):(\d+):(\d+)\]/g

const each = (processes, measure) => Object.fromEntries(Object.entries(processes).map(([name, pid]) => [name, measure(pid)]))
const sum = (numbers) => Object.values(numbers).reduce((total, number) => total + number, 0)

/** After it had nothing to do for a while. */
async function idleMemory(server) {
  await pause(4000)
  const used = each(server.processes(), memory)
  return { ...used, all: sum(used), all_without_sharing: sum(each(server.processes(), ownMemory)) }
}

/** The first start makes the database. */
export async function starts(server, again) {
  const first = await start(server)
  const idle = await idleMemory(server)
  await server.stop()
  const second = again()
  const later = await start(second)
  await second.stop()
  return { first_ms: first.answers, first_usable_ms: first.usable, later_ms: later.answers, later_usable_ms: later.usable, idle_mb: idle }
}

async function start(server) {
  const began = performance.now()
  const answers = await server.start()
  await server.usable()
  return { answers, usable: performance.now() - began }
}

async function timed(ask) {
  const began = performance.now()
  const { status, text } = await ask()
  if (status !== 200) throw new Error(`${status}: ${text.slice(0, 300)}`)
  return { ms: performance.now() - began, kb: text.length / 1024 }
}

export async function withData(server) {
  const { answers, usable } = await start(server)
  try {
    const idle = await idleMemory(server)
    const first = await timed(server.list)
    const lists = []
    for (let count = 0; count < 20; count++) lists.push(await timed(server.list))
    // Each chat once, as nobody has it in memory yet.
    const opened = []
    const chats = (await server.chats()).filter((_, number) => number % 10 === 0)
    for (const chat of chats) opened.push(await timed(() => server.open(chat)))
    const after = await idleMemory(server)
    const ms = (all) => all.map((one) => one.ms)
    return {
      start_ms: answers, start_usable_ms: usable, idle_mb: idle, used_mb: after,
      list_first_ms: first.ms, list_ms: middle(ms(lists)), list_kb: first.kb,
      open_first_ms: opened[0].ms, open_ms: middle(ms(opened)), open_most_ms: Math.max(...ms(opened)), open_kb: middle(opened.map((one) => one.kb)),
    }
  } finally {
    await server.stop()
  }
}

/** Notes when each piece arrived first. Some events repeat what was there before. */
class Arrivals {
  waits = []
  ready = new Set()
  ended = new Map()
  seen = new Map()
  first = Infinity
  last = 0
  shown = []

  read = (text) => {
    const at = now()
    for (const [, kind, agent, count, sent] of text.matchAll(MARK)) {
      if (kind === "r") this.ready.add(agent)
      else if (kind === "e") this.ended.set(agent, Number(count))
      else if (!this.isKnown(agent, count)) {
        this.waits.push(at - Number(sent))
        this.first = Math.min(this.first, Number(sent))
        this.last = at
        this.shown.push(at)
      }
    }
  }

  isKnown(agent, count) {
    const known = this.seen.get(agent) ?? this.seen.set(agent, new Set()).get(agent)
    const { size } = known
    return known.add(count).size === size
  }
}

function countSaved(texts) {
  const saved = new Arrivals()
  texts.forEach(saved.read)
  return saved.waits.length
}

/** Who uses the processors while the agents write, in processors: 4 is all of a machine with 4. */
async function shares(processes, program, seconds) {
  const agents = running(program)
  const look = () => ({ at: now(), agents: sumOfTimes(agents), machine: machineTime(), script: process.cpuUsage(), threads: each(processes, threadTimes) })
  const before = look()
  await pause(seconds * 1000)
  const after = look()
  const took = (after.at - before.at) / 1e6
  const used = Object.entries(after.threads).map(([name, threads]) => {
    const times = [...threads].map(([thread, time]) => (time - (before.threads[name].get(thread) ?? 0)) / took)
    return [name, { all: sum(times), busiest_thread: Math.max(...times) }]
  })
  const script = (after.script.user + after.script.system - before.script.user - before.script.system) / 1e6
  return {
    ...Object.fromEntries(used), agents: (after.agents - before.agents) / took,
    script: script / took, machine: (after.machine - before.machine) / took,
  }
}

/** Agents that all write at once: words at an even pace, or tool calls as fast as they are read. */
export async function streaming(server, { agents, isBurst = false, rate, seconds }) {
  const go = join(server.home, "go")
  rmSync(go, { force: true })
  await start(server)
  const arrivals = new Arrivals()
  let result
  try {
    await server.prepare()
    const ids = []
    for (let number = 0; number < agents; number++) ids.push(await server.agent(`agent-${number}`))
    const leave = await server.follow({ agents: ids }, arrivals.read)
    for (const [number, id] of ids.entries()) await server.say(id, `speed=${isBurst ? "burst" : "stream"},${number},${rate},${seconds},${go}`)
    await until("all agents to be ready", () => arrivals.ready.size === agents, 90)
    await pause(1500)

    const processes = server.processes()
    const before = each(processes, processorTime)
    const stopWatching = watchMemory(processes)
    const wrote = now()
    writeFileSync(go, "")
    // The agents end when they have written everything, and their time with them.
    const share = isBurst ? {} : await shares(processes, join(server.programs.folder, "agent"), seconds - 1)
    // What is missing when nothing has come for ten seconds is lost.
    const all = agents * (isBurst ? rate * 2 : rate * seconds)
    await until("all pieces", () => arrivals.waits.length >= all || now() - Math.max(arrivals.last, wrote) > 10e6, seconds + 60)
    const after = each(processes, processorTime)
    const processor = Object.fromEntries(Object.keys(before).map((name) => [name, after[name] - before[name]]))
    await pause(1000)
    const most = stopWatching()
    leave()
    const waits = arrivals.waits.sort((a, b) => a - b)
    result = {
      agents, pieces: all, lost: all - waits.length,
      wait_median_ms: percentile(waits, 50) / 1000, wait_99_ms: percentile(waits, 99) / 1000, wait_most_ms: waits.at(-1) / 1000,
      half_shown_s: (arrivals.shown[Math.ceil(all / 2)] - wrote) / 1e6, all_shown_s: (arrivals.last - wrote) / 1e6,
      per_second: waits.length / ((arrivals.last - arrivals.first) / 1e6),
      processor_s: { ...processor, all: sum(processor) }, processors: share, most_mb: most,
    }
  } finally {
    await server.stop()
  }
  return { ...result, not_saved: result.pieces - countSaved(server.savedTexts()) }
}

/** Asks again and again, and remembers how long the longest answer took. */
function asking(ask) {
  const longest = { ms: 0, count: 0 }
  let isOver = false
  const loop = (async () => {
    while (!isOver) {
      const { ms } = await timed(ask)
      longest.ms = Math.max(longest.ms, ms)
      longest.count++
      await pause(2)
    }
  })()
  return {
    /** The longest since the last time. */
    take: () => { const { ms } = longest; longest.ms = 0; return ms },
    stop: () => { isOver = true; return loop },
  }
}

export async function largeRepository(server) {
  await start(server)
  const undo = []
  try {
    const [chat] = await server.chats()
    const workspace = await server.workspace(chat)
    const idle = await idleMemory(server)
    const health = asking(() => server.request("GET", server.health))
    const folder = asking(() => server.folder(workspace))
    await pause(1500)
    const quiet = { health: health.take(), folder: folder.take() }

    const heard = []
    const stopWatching = watchMemory(server.processes(), 50)
    const began = performance.now()
    const leave = await server.follow({ workspace }, (text) => server.isAboutFiles(text) && heard.push({ at: performance.now(), text }))
    await until("the first list of changes", () => heard.length, 60)
    const watching = heard[0].at - began
    await pause(1500)
    const longest = { health: health.take(), folder: folder.take() }

    const shown = []
    for (const number of [10, 20, 30, 40, 50, 60, 70]) {
      const path = `d${number}/e07/f03.txt`
      const file = join(workspace.folder, path)
      undo.push([file, readFileSync(file)])
      const changed = performance.now()
      writeFileSync(file, "changed\n")
      // The first list can name it too, as the last round put it back.
      const event = await until("the changed file", () => heard.find(({ at, text }) => at > changed && text.includes(path)), 30)
      shown.push(event.at - changed)
      await pause(700)
    }
    const later = { health: health.take(), folder: folder.take() }
    const most = stopWatching()
    const settled = await idleMemory(server)
    await Promise.all([health.stop(), folder.stop()])
    leave()
    return {
      idle_mb: idle, most_mb: most, watching_mb: settled, watch_ms: watching, shown_ms: middle(shown), shown_most_ms: Math.max(...shown),
      longest_before_ms: quiet, longest_at_start_ms: longest, longest_at_changes_ms: later,
    }
  } finally {
    await server.stop()
    for (const [file, content] of undo) writeFileSync(file, content)
  }
}
