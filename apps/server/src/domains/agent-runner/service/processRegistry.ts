import path from "node:path"
import type { Writable } from "node:stream"
import { eq } from "drizzle-orm"
import { db } from "../../../db/index.js"
import { agents as agentsTable, repos as reposTable } from "../../../db/schema.js"
import { getProvider } from "../../providers/registry.js"
import { killWorktreeProcesses } from "../../git/processes.js"
import { logger } from "../../../logger.js"
import { getPendingQuestion } from "../../../askStore.js"
import { getPendingApproval } from "../../../approvalStore.js"

/**
 * Handle on a running turn. A spawned CLI's `ChildProcess` satisfies this
 * structurally; an in-process provider turn supplies an object whose `kill`
 * aborts the turn (cooperative — the provider must honour the signal) and
 * whose `stdin` is a Writable that parses the same stream-json lines the
 * control protocol writes, so injection and control responses reach it.
 */
export interface RunningTurn {
  pid?: number
  stdin?: Writable | null
  kill(signal?: NodeJS.Signals | number): boolean
}

// Registry of running agent turns (CLI processes or in-process turns)
export const runningProcesses = new Map<string, RunningTurn>()

// Promise of each in-flight turn (resolves once finalize has run). Lets the
// shutdown path wait for the partial message to be persisted before exiting.
const turnPromises = new Map<string, Promise<void>>()

// Why a turn was stopped, when the stop came from the server rather than the
// user (e.g. a restart). Consumed once by finalize and appended to the
// message so the transcript says why the agent went quiet.
const stopReasons = new Map<string, string>()

export function trackTurn(agentId: string, turn: Promise<void>): void {
  turnPromises.set(agentId, turn)
  turn.catch(() => {}).finally(() => {
    if (turnPromises.get(agentId) === turn) turnPromises.delete(agentId)
  })
}

export function takeStopReason(agentId: string): string | undefined {
  const reason = stopReasons.get(agentId)
  stopReasons.delete(agentId)
  return reason
}

/**
 * Stop every running turn and wait (bounded) for each to finalize, so the
 * text streamed so far is persisted and `message:done` reaches the clients
 * before the process exits. Returns the number of turns that were running.
 */
export async function stopAllRunningTurns(reason: string, timeoutMs: number): Promise<number> {
  const agentIds = [...runningProcesses.keys()]
  if (agentIds.length === 0) return 0
  logger.info({ agentIds, reason }, "[runner] stopping running turns")
  const pending = agentIds.map((id) => turnPromises.get(id)).filter((p): p is Promise<void> => !!p)
  for (const id of agentIds) stopAgent(id, reason)
  await Promise.race([
    Promise.allSettled(pending),
    new Promise<void>((resolve) => setTimeout(resolve, timeoutMs).unref()),
  ])
  return agentIds.length
}

// Legacy: resolve claude binary for backward compat (used by PR review/chat,
// title gen). Delegates to the claude provider so
// there's a single cached binary path across the runner and the legacy callers.
export function getClaudeBin(): string {
  return getProvider("claude").resolveBinary()
}

export function stopAgent(agentId: string, reason?: string): boolean {
  const proc = runningProcesses.get(agentId)
  if (!proc) return false
  if (reason) stopReasons.set(agentId, reason)
  try {
    // Kill the entire process group so child processes die too. An in-process
    // turn has no pid; its kill() aborts the turn directly.
    if (proc.pid) process.kill(-proc.pid, "SIGTERM")
    else proc.kill("SIGTERM")
  } catch {
    // Fallback to direct kill
    try { proc.kill("SIGTERM") } catch { /* dead */ }
  }
  // Force kill after 5s if still alive. Also clear streaming flag as a safety
  // net in case the close event never fires (zombie process).
  setTimeout(() => {
    try {
      if (proc.pid) process.kill(-proc.pid, "SIGKILL")
    } catch { /* dead */ }
    try { proc.kill("SIGKILL") } catch { /* dead */ }
    if (runningProcesses.has(agentId)) {
      runningProcesses.delete(agentId)
      db.update(agentsTable).set({ streaming: 0 }).where(eq(agentsTable.id, agentId)).run()
    }
    // Kill orphaned tool processes (eslint, dev servers, etc.) that the CLI
    // spawned in separate process groups and couldn't clean up in time.
    cleanupOrphanedProcesses(agentId)
  }, 5000)
  return true
}

/**
 * End the turn by terminating only the CLI process. Unlike `stopAgent` this
 * leaves the worktree's own processes (dev servers, long-running scripts the
 * agent started) untouched — it is for a CLI that outlived its final result
 * because of background tasks, not for aborting the agent's work.
 */
export function endTurn(agentId: string): boolean {
  const proc = runningProcesses.get(agentId)
  if (!proc?.pid) return false
  try { proc.kill("SIGTERM") } catch { /* dead */ }
  setTimeout(() => {
    // Escalate only while this exact handle is still the agent's running turn.
    // `finalize` clears the registry on every exit path, so a missing or
    // replaced entry means the process is gone and its pid may since have been
    // reused — by the OS, or by the next turn for the same agent.
    if (runningProcesses.get(agentId) !== proc) return
    try { proc.kill("SIGKILL") } catch { /* dead */ }
  }, 5000).unref()
  return true
}

/**
 * True when the agent's CLI already emitted its final `result` (the runner
 * closed its stdin) but is still alive, typically because a Monitor or
 * background Bash task keeps it running. Such a turn can no longer take an
 * injected message.
 */
export function isTurnLingering(agentId: string): boolean {
  const proc = runningProcesses.get(agentId)
  return !!proc?.pid && !!proc.stdin && proc.stdin.writableEnded
}

/**
 * End a lingering turn (see `isTurnLingering`) and wait, bounded, for it to
 * finalize so the next turn can start. A CLI that closed stdin on a normal
 * `result` exits within milliseconds, so it first gets `graceMs` to exit on
 * its own and is only terminated if it is still alive after that. Returns
 * false when the turn was not lingering, leaving it untouched.
 */
export async function endLingeringTurn(agentId: string, graceMs = 1500, timeoutMs = 6000): Promise<boolean> {
  if (!isTurnLingering(agentId)) return false
  const proc = runningProcesses.get(agentId)
  const turn = turnPromises.get(agentId)
  if (turn) await settleWithin(turn, graceMs)
  if (runningProcesses.get(agentId) !== proc) return true
  if (!endTurn(agentId)) return false
  logger.info({ agentId }, "[runner] ended lingering turn so a new message can start the next one")
  if (turn) await settleWithin(turn, timeoutMs)
  return true
}

function settleWithin(turn: Promise<void>, ms: number): Promise<void> {
  return Promise.race([
    turn.catch(() => {}),
    new Promise<void>((resolve) => setTimeout(resolve, ms).unref()),
  ])
}

function cleanupOrphanedProcesses(agentId: string): void {
  try {
    const agent = db.select().from(agentsTable).where(eq(agentsTable.id, agentId)).get()
    if (!agent?.repoId) return
    const repo = db.select().from(reposTable).where(eq(reposTable.id, agent.repoId)).get()
    if (!repo) return
    const worktreePath = agent.noWorktree ? repo.path : path.join(repo.workspacesPath, agent.location)
    killWorktreeProcesses(worktreePath).then(({ killed }) => {
      if (killed > 0) logger.info({ agentId, killed, worktreePath }, "[stopAgent] cleaned up orphaned processes")
    }).catch(() => {})
  } catch { /* best effort */ }
}

export function isAgentRunning(agentId: string): boolean {
  return runningProcesses.has(agentId)
}

/**
 * Running turns that are still doing work. A turn blocked on an
 * AskUserQuestion is idle: the user may not answer for hours, so restart-when-
 * idle does not wait for it (the question is lost on restart either way).
 */
export function countBusyTurns(): number {
  let busy = 0
  for (const agentId of runningProcesses.keys()) {
    // Blocked on a human either way, so neither counts as busy work that a
    // planned restart should wait for.
    if (!getPendingQuestion(agentId) && !getPendingApproval(agentId)) busy++
  }
  return busy
}

// Clears any stale streaming=1 rows at startup. The in-memory runningProcesses
// Map is empty on boot, so any row claiming to stream is a leftover from a
// previous process that died mid-run.
export function resetStreamingFlags(): void {
  db.update(agentsTable).set({ streaming: 0 }).where(eq(agentsTable.streaming, 1)).run()
}

const MODEL_ALIASES: Record<string, string> = {
  "Opus 5.5":   "claude-opus-5-5",
  "Opus 5":     "claude-opus-5",
  "Opus 4.8":   "claude-opus-4-8",
  "Opus 4.7":   "claude-opus-4-7",
  "Opus 4.6":   "claude-opus-4-6",
  "Sonnet 5":   "claude-sonnet-5",
  "Sonnet 4.6": "claude-sonnet-4-6",
  "Haiku 4.5":  "claude-haiku-4-5",
}

/** Resolve a display name ("Sonnet 4.6") or API id to an API model id. */
export function resolveModelAlias(model: string | undefined, fallback = "claude-sonnet-4-6"): string {
  if (!model) return fallback
  // Already an API id (starts with "claude-")
  if (model.startsWith("claude-")) return model
  return MODEL_ALIASES[model] ?? fallback
}
