import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import { eq } from "drizzle-orm"
import * as path from "node:path"
import { fileURLToPath } from "node:url"
import { agents as agentsTable, messages as messagesTable, repos as reposTable } from "../../../db/schema.js"
import {
  createTestDb, captureWsEvents, silenceLogs, waitFor,
  type TestDb, type CapturedWsEvents, type SilencedLogs,
} from "../../../../test/harness.js"
import { registerProvider, _resetProviders } from "../../providers/registry.js"
import type { ProviderAdapter } from "../../providers/providers.types.js"
import { runAgent } from "../agent-runner.service.js"
import { spawn } from "node:child_process"
import { setPendingQuestion, clearPendingQuestion } from "../../../askStore.js"
import { countBusyTurns, endLingeringTurn, endTurn, isTurnLingering, resolveModelAlias, trackTurn, runningProcesses, stopAllRunningTurns, stopAgent, takeStopReason, type RunningTurn } from "./processRegistry.js"

const SERVER_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "..", "..")
const FAKE_BIN = path.join(SERVER_ROOT, "test", "fixtures", "fake-claude.mjs")
const SLOW_FIXTURE = path.join(SERVER_ROOT, "test", "fixtures", "streams", "slow-stream.json")

// Claude-format test provider driving the fake binary with a long per-event
// delay, so the turn is still running when the shutdown path stops it.
function makeSlowProvider(): ProviderAdapter {
  return {
    id: "claude",
    name: "Slow Test Claude",
    capabilities: {
      sessionResume: false, sessionContinue: false, planMode: false, streamingJson: true,
      toolUseEvents: true, thinkingBlocks: true, askUserQuestion: false,
      systemPromptFlag: true, allowedToolsRestriction: false, subAgentSupport: false,
      effortLevels: [],
      permissionModes: [],
    },
    resolveBinary: () => process.execPath,
    isAvailable: () => true,
    buildSpawnArgs: () => ({
      bin: process.execPath,
      args: [FAKE_BIN],
      env: { HUXFLUX_FAKE_FIXTURE: SLOW_FIXTURE, HUXFLUX_FAKE_DELAY_MS: "400" },
    }),
    parseStreamLine: () => null,
    resolveModel: (m) => m || "claude-sonnet-4-6",
    getModels: () => [],
  }
}

interface Ctx {
  testDb: TestDb
  capture: CapturedWsEvents
  logs: SilencedLogs
  agentId: string
}

function setup(): Ctx {
  const logs = silenceLogs()
  const testDb = createTestDb()
  const agentId = "agent-stop-1"
  const repoId = "repo-stop-1"
  const now = new Date().toISOString()
  testDb.db.insert(reposTable).values({
    id: repoId, name: "owner/repo", path: "/tmp/no-such",
    workspacesPath: "/tmp/no-such/.workspaces",
    branchFrom: "origin/main", remote: "origin", createdAt: now,
  }).run()
  testDb.db.insert(agentsTable).values({
    id: agentId, repoId, title: "Stoppable", status: "in-progress",
    branch: "wip/stop", model: "Sonnet 4.6", location: "loc",
    provider: "slow-provider", createdAt: now, updatedAt: now,
  }).run()
  const capture = captureWsEvents([agentId])
  return { testDb, capture, logs, agentId }
}

describe("stopAllRunningTurns", () => {
  let ctx: Ctx
  beforeEach(() => {
    ctx = setup()
    registerProvider("slow-provider", makeSlowProvider())
  })
  afterEach(() => {
    _resetProviders()
    ctx.capture.restore()
    ctx.testDb.close()
    ctx.logs.restore()
  })

  it("returns 0 and resolves immediately when nothing is running", async () => {
    expect(await stopAllRunningTurns("test", 1000)).toBe(0)
  })

  it("stops a running turn, persists the partial text with an interrupted note, and waits for finalize", async () => {
    const turn = runAgent("go", { agentId: ctx.agentId, worktreePath: "/tmp/no-such-worktree", model: "Sonnet 4.6", provider: "slow-provider" })
    await waitFor(() => runningProcesses.has(ctx.agentId), { timeoutMs: 5000 })
    // Let at least one text chunk stream in before stopping.
    await waitFor(() => ctx.capture.events.some((e) => e.type === "message:chunk"), { timeoutMs: 5000 })

    const stopped = await stopAllRunningTurns("the Huxflux server was restarting", 5000)
    expect(stopped).toBe(1)
    // Finalize has already run by the time the drain resolves.
    expect(runningProcesses.has(ctx.agentId)).toBe(false)

    const agent = ctx.testDb.db.select().from(agentsTable).where(eq(agentsTable.id, ctx.agentId)).get()
    expect(agent?.streaming).toBe(0)

    const msg = ctx.testDb.db.select().from(messagesTable)
      .where(eq(messagesTable.agentId, ctx.agentId)).all()
      .find((m) => m.role === "assistant")
    expect(msg).toBeDefined()
    expect(msg!.durationMs).not.toBeNull()
    expect(msg!.content).toContain("Working on it")
    expect(msg!.content).toContain("*Turn interrupted: the Huxflux server was restarting. Send a message to continue.*")

    const done = ctx.capture.events.find((e) => e.type === "message:done")
    expect(done).toBeDefined()
    expect((done as { message: { content: string } }).message.content).toContain("Turn interrupted")
    // The stop reason is consumed exactly once.
    expect(takeStopReason(ctx.agentId)).toBeUndefined()
    await turn
  })

  it("a plain user stop leaves no interrupted note", async () => {
    const turn = runAgent("go", { agentId: ctx.agentId, worktreePath: "/tmp/no-such-worktree", model: "Sonnet 4.6", provider: "slow-provider" })
    await waitFor(() => ctx.capture.events.some((e) => e.type === "message:chunk"), { timeoutMs: 5000 })
    expect(stopAgent(ctx.agentId)).toBe(true)
    await turn
    const msg = ctx.testDb.db.select().from(messagesTable)
      .where(eq(messagesTable.agentId, ctx.agentId)).all()
      .find((m) => m.role === "assistant")
    expect(msg!.content).not.toContain("Turn interrupted")
    expect(msg!.durationMs).not.toBeNull()
  })
})

describe("resolveModelAlias", () => {
  it("returns the fallback when model is undefined", () => {
    expect(resolveModelAlias(undefined)).toBe("claude-sonnet-4-6")
    expect(resolveModelAlias(undefined, "claude-opus-4-7")).toBe("claude-opus-4-7")
  })

  it("returns an API id unchanged", () => {
    expect(resolveModelAlias("claude-opus-4-6")).toBe("claude-opus-4-6")
    expect(resolveModelAlias("claude-haiku-4-5")).toBe("claude-haiku-4-5")
  })

  it("translates known display names to API ids", () => {
    expect(resolveModelAlias("Sonnet 4.6")).toBe("claude-sonnet-4-6")
    expect(resolveModelAlias("Opus 4.7")).toBe("claude-opus-4-7")
    expect(resolveModelAlias("Opus 4.6")).toBe("claude-opus-4-6")
    expect(resolveModelAlias("Haiku 4.5")).toBe("claude-haiku-4-5")
  })

  it("falls back when the display name is unknown", () => {
    expect(resolveModelAlias("Mystery 9.9")).toBe("claude-sonnet-4-6")
    expect(resolveModelAlias("Mystery 9.9", "claude-opus-4-7")).toBe("claude-opus-4-7")
  })

  it("treats the empty string as missing (returns the fallback)", () => {
    expect(resolveModelAlias("")).toBe("claude-sonnet-4-6")
  })
})

describe("endTurn", () => {
  const agentId = "agent-end-turn"
  afterEach(() => { runningProcesses.delete(agentId) })

  it("returns false when the agent has no running process", () => {
    expect(endTurn("nobody")).toBe(false)
  })

  it("terminates only the tracked CLI process, leaving its children alone", async () => {
    // A shell that starts a long-lived child in the same process group, then
    // waits. stopAgent would kill the group; endTurn must hit only the shell.
    const proc = spawn("sh", ["-c", "sleep 30 >/dev/null 2>&1 & echo $!; wait"], { stdio: ["ignore", "pipe", "ignore"] })
    const childPid = await new Promise<number>((resolve) => {
      proc.stdout!.once("data", (chunk: Buffer) => resolve(parseInt(chunk.toString().trim(), 10)))
    })
    runningProcesses.set(agentId, proc)

    const exit = new Promise<string | null>((resolve) => proc.on("exit", (_code, signal) => resolve(signal)))
    expect(endTurn(agentId)).toBe(true)
    expect(await exit).toBe("SIGTERM")

    let childAlive = true
    try { process.kill(childPid, 0) } catch { childAlive = false }
    expect(childAlive).toBe(true)
    process.kill(childPid, "SIGKILL")
  })

  // The SIGKILL escalation fires 5s after the SIGTERM. By then the handle may
  // be gone (finalize clears the registry on every exit path) and the pid may
  // belong to something else, so the escalation must check the registry.
  function trackKills(): { proc: RunningTurn, signals: (NodeJS.Signals | number | undefined)[] } {
    const signals: (NodeJS.Signals | number | undefined)[] = []
    return { proc: { pid: 999999, kill: (signal) => { signals.push(signal); return true } }, signals }
  }

  it("escalates to SIGKILL when the turn is still registered after the grace period", () => {
    vi.useFakeTimers()
    try {
      const { proc, signals } = trackKills()
      runningProcesses.set(agentId, proc)
      expect(endTurn(agentId)).toBe(true)
      expect(signals).toEqual(["SIGTERM"])
      vi.advanceTimersByTime(5000)
      expect(signals).toEqual(["SIGTERM", "SIGKILL"])
    } finally {
      vi.useRealTimers()
    }
  })

  it("skips the SIGKILL once the turn has left the registry", () => {
    vi.useFakeTimers()
    try {
      const { proc, signals } = trackKills()
      runningProcesses.set(agentId, proc)
      expect(endTurn(agentId)).toBe(true)
      // The CLI exited on its own and finalize cleared the registry.
      runningProcesses.delete(agentId)
      vi.advanceTimersByTime(5000)
      expect(signals).toEqual(["SIGTERM"])
    } finally {
      vi.useRealTimers()
    }
  })

  it("skips the SIGKILL when a new turn has replaced the handle", () => {
    vi.useFakeTimers()
    try {
      const first = trackKills()
      runningProcesses.set(agentId, first.proc)
      expect(endTurn(agentId)).toBe(true)
      const second = trackKills()
      runningProcesses.set(agentId, second.proc)
      vi.advanceTimersByTime(5000)
      expect(first.signals).toEqual(["SIGTERM"])
      expect(second.signals).toEqual([])
    } finally {
      vi.useRealTimers()
    }
  })
})

describe("countBusyTurns", () => {
  const ids = ["busy-1", "busy-2", "asking-1"]
  const turn: RunningTurn = { kill: () => true }
  beforeEach(() => { for (const id of ids) runningProcesses.set(id, turn) })
  afterEach(() => {
    for (const id of ids) { runningProcesses.delete(id); clearPendingQuestion(id) }
  })

  it("counts every running turn when none is waiting on a question", () => {
    expect(countBusyTurns()).toBe(3)
  })

  it("does not count a turn blocked on an AskUserQuestion", () => {
    setPendingQuestion("asking-1", "req-1", "tu-1", [{ question: "Which?" }])
    expect(countBusyTurns()).toBe(2)
  })

  it("is zero when every running turn is waiting on a question", () => {
    for (const id of ids) setPendingQuestion(id, `req-${id}`, `tu-${id}`, [{ question: "Which?" }])
    expect(countBusyTurns()).toBe(0)
  })
})

describe("endLingeringTurn", () => {
  const agentId = "agent-lingering"
  afterEach(() => { runningProcesses.delete(agentId) })

  // A CLI stand-in that keeps running after its stdin closes, like a Claude
  // CLI held open by a Monitor task after its final result.
  function spawnTurn(cmd: string[] = ["sleep", "30"]): { proc: ReturnType<typeof spawn>, exited: Promise<string | null> } {
    const proc = spawn(cmd[0]!, cmd.slice(1), { stdio: ["pipe", "ignore", "ignore"] })
    runningProcesses.set(agentId, proc)
    const exited = new Promise<string | null>((resolve) => proc.on("exit", (_code, signal) => {
      // finalize clears the registry on exit
      runningProcesses.delete(agentId)
      resolve(signal)
    }))
    trackTurn(agentId, exited.then(() => {}))
    return { proc, exited }
  }

  it("leaves a turn alone while its stdin is still open", async () => {
    const { proc, exited } = spawnTurn()
    expect(isTurnLingering(agentId)).toBe(false)
    expect(await endLingeringTurn(agentId)).toBe(false)
    expect(proc.exitCode).toBeNull()
    expect(proc.signalCode).toBeNull()
    proc.kill("SIGKILL")
    await exited
  })

  it("ends a turn whose stdin was closed after its result and waits for it to finalize", async () => {
    const { proc } = spawnTurn()
    proc.stdin!.end()
    expect(isTurnLingering(agentId)).toBe(true)
    expect(await endLingeringTurn(agentId, 100)).toBe(true)
    expect(proc.signalCode).toBe("SIGTERM")
    expect(runningProcesses.has(agentId)).toBe(false)
  })

  it("does not terminate a CLI that exits on its own within the grace period", async () => {
    // Exits as soon as stdin closes, like a CLI after a normal result.
    const { proc } = spawnTurn(["sh", "-c", "cat >/dev/null"])
    proc.stdin!.end()
    expect(await endLingeringTurn(agentId)).toBe(true)
    expect(proc.signalCode).toBeNull()
    expect(proc.exitCode).toBe(0)
    expect(runningProcesses.has(agentId)).toBe(false)
  })

  it("is false for a turn without a stdin pipe or a pid", async () => {
    runningProcesses.set(agentId, { kill: () => true })
    expect(isTurnLingering(agentId)).toBe(false)
    expect(await endLingeringTurn(agentId)).toBe(false)
  })

  it("is false when the agent has no running turn", async () => {
    expect(await endLingeringTurn("nobody")).toBe(false)
  })
})
