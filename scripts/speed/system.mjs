// What the system knows about processes, and small helpers.

import { execFileSync } from "node:child_process"
import { readFileSync, readdirSync, readlinkSync } from "node:fs"

export const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms))

/** In microseconds, on the clock that the simulated agents use. */
export const now = () => Number(process.hrtime.bigint() / 1000n)

export async function until(what, check, seconds = 60) {
  const late = Date.now() + seconds * 1000
  for (;;) {
    const found = await check()
    if (found) return found
    if (Date.now() > late) throw new Error(`waited ${seconds} s for ${what}`)
    await pause(10)
  }
}

const read = (path) => readFileSync(path, "utf8")

/** Linux lists them by the thread that started them. */
export function childrenOf(pid) {
  const lists = readdirSync(`/proc/${pid}/task`).map((thread) => read(`/proc/${pid}/task/${thread}/children`))
  return lists.join(" ").split(" ").filter(Boolean).map(Number)
}
export const commandOf = (pid) => read(`/proc/${pid}/cmdline`).split("\0")

/** In MB, with the parts of the program that several processes share counted in each. */
export const memory = (pid) => Number(/VmRSS:\s+(\d+)/.exec(read(`/proc/${pid}/status`))[1]) / 1024
/** In MB, with what is shared divided among those who share it. */
export const ownMemory = (pid) => Number(/^Pss:\s+(\d+)/m.exec(read(`/proc/${pid}/smaps_rollup`))[1]) / 1024

function timeIn(file) {
  const fields = read(file).split(") ").pop().split(" ")
  return (Number(fields[11]) + Number(fields[12])) / 100
}

/** In seconds, without processes that it started. */
export const processorTime = (pid) => timeIn(`/proc/${pid}/stat`)

function runs(pid, program) {
  try {
    return readlinkSync(`/proc/${pid}/exe`) === program
  } catch {
    // It ended, or belongs to the system.
    return false
  }
}

/** All that run the same program, such as the simulated agents. */
export const running = (program) => readdirSync("/proc").filter((pid) => /^\d+$/.test(pid) && runs(pid, program))

export function sumOfTimes(pids) {
  return pids.reduce((total, pid) => total + processorTime(pid), 0)
}

export function threadTimes(pid) {
  return new Map(readdirSync(`/proc/${pid}/task`).map((thread) => [thread, timeIn(`/proc/${pid}/task/${thread}/stat`)]))
}

export function machineTime() {
  const [user, nice, system, , , interrupts, softInterrupts] = read("/proc/stat").split("\n")[0].split(/\s+/).slice(1).map(Number)
  return (user + nice + system + interrupts + softInterrupts) / 100
}

/** A new network has its loopback turned off, and Node can't turn it on. */
export function turnOnLoopback() {
  const program = "import fcntl,socket,struct;fcntl.ioctl(socket.socket(),0x8914,struct.pack('16sH14s',b'lo',1,b''))"
  execFileSync("python3", ["-c", program])
}

export function middle(numbers) {
  const sorted = [...numbers].sort((a, b) => a - b)
  const half = Math.floor(sorted.length / 2)
  return sorted.length % 2 ? sorted[half] : (sorted[half - 1] + sorted[half]) / 2
}

export function percentile(sorted, percent) {
  return sorted[Math.min(sorted.length - 1, Math.floor((sorted.length * percent) / 100))]
}

/** Samples the memory of named processes until it is stopped, and keeps the most of each and of all. */
export function watchMemory(processes, every = 200) {
  const most = {}
  const look = () => {
    let all = 0
    for (const [name, pid] of Object.entries(processes)) {
      const used = memory(pid)
      all += used
      most[name] = Math.max(most[name] ?? 0, used)
    }
    most.all = Math.max(most.all ?? 0, all)
  }
  look()
  const timer = setInterval(look, every)
  return () => {
    clearInterval(timer)
    look()
    return most
  }
}
