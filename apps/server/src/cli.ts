#!/usr/bin/env node
// __PKG_VERSION__ is injected at build time by tsup from package.json
declare const __PKG_VERSION__: string
const VERSION = typeof __PKG_VERSION__ !== "undefined" ? __PKG_VERSION__ : "dev"

// Enforce Node.js version — 22.6+ required (LTS), 25+ not yet supported
const [nodeMajor, nodeMinor] = process.versions.node.split(".").map(Number)
if (nodeMajor < 22 || (nodeMajor === 22 && nodeMinor < 6)) {
  console.error(`\nError: Huxflux requires Node.js 22.6 or later (you have ${process.versions.node})`)
  console.error(`\n  Fix with nvm:  nvm install 22 && nvm use 22`)
  console.error(`  Or download:   https://nodejs.org\n`)
  process.exit(1)
}
if (nodeMajor > 24) {
  console.warn(`\nWarning: Node.js ${process.versions.node} is not fully supported yet.`)
  console.warn(`  Terminal features may not work. Recommended: Node.js 22 (LTS).`)
  console.warn(`  Switch with nvm: nvm install 22 && nvm use 22\n`)
}

import { spawn, spawnSync } from "node:child_process"
import * as crypto from "node:crypto"
import * as fs from "node:fs"
import * as os from "node:os"
import * as path from "node:path"
import * as readline from "node:readline"
import { fileURLToPath } from "node:url"
import { isFirejailAvailable, sandboxStatus } from "./sandbox.js"
import type { SandboxConfig } from "./sandbox.js"
import { toString as qrToString } from "qrcode"
import { authenticateProxy } from "./domains/proxy-connector/proxyAuth.js"
import { dropGithubPackagesPin, npmEnv } from "./npmRegistry.js"
import { buildLauncherTail, getServiceEnvFilePath, resolveSupervisorCommand } from "./serviceLauncher.js"
import { runAgentCommand } from "./domains/mcp/agentCli.js"

// ── Paths ─────────────────────────────────────────────────────────────────────

const DATA_DIR     = process.env.HUXFLUX_DIR?.trim()
  ? path.resolve(process.env.HUXFLUX_DIR.trim())
  : path.join(os.homedir(), "huxflux") // keep in sync with config.ts DATA_DIR
const CONFIG_FILE  = path.join(DATA_DIR, "config.json")
const PID_FILE     = path.join(DATA_DIR, "server.pid")
const PORT_FILE    = path.join(DATA_DIR, "server.port")
const LOG_FILE     = path.join(DATA_DIR, "server.log")
const CRASH_LOG    = path.join(DATA_DIR, process.env.NODE_ENV === "development" ? "crash.dev.log" : "crash.log")
const DB_FILE      = path.join(DATA_DIR, "huxflux.db")
const DB_BAK       = DB_FILE + ".bak"
const DB_BAK2      = DB_FILE + ".bak2"
const WORKSPACES   = path.join(DATA_DIR, "workspaces")
const SERVER_ENTRY = path.join(fileURLToPath(import.meta.url), "../index.js")

// ── Config ────────────────────────────────────────────────────────────────────

interface Config {
  token: string
  port: number
  sandbox?: SandboxConfig
  disclaimerShown?: boolean
  /** Public proxy the server tunnels through so clients reach it over the
   * Internet (e.g. wss://proxy.example.com). Empty/absent = direct only. */
  proxyUrl?: string
  /** Name the built-in MCP server reports to clients. Absent = "huxflux". */
  mcpServerName?: string
}

function ensureDataDir() {
  fs.mkdirSync(DATA_DIR, { recursive: true })
}

function loadConfig(): Config {
  ensureDataDir()
  if (fs.existsSync(CONFIG_FILE)) {
    return JSON.parse(fs.readFileSync(CONFIG_FILE, "utf8")) as Config
  }
  const cfg: Config = {
    token: crypto.randomBytes(32).toString("hex"),
    port: 4321,
  }
  saveConfig(cfg)
  return cfg
}

function saveConfig(cfg: Config) {
  ensureDataDir()
  fs.writeFileSync(CONFIG_FILE, JSON.stringify(cfg, null, 2), { mode: 0o600 })
}

// ── Process management ────────────────────────────────────────────────────────

function getRunningPid(): number | null {
  if (!fs.existsSync(PID_FILE)) return null
  const raw = fs.readFileSync(PID_FILE, "utf8").trim()
  const pid = parseInt(raw, 10)
  if (isNaN(pid)) return null
  try {
    process.kill(pid, 0)
    return pid
  } catch {
    fs.unlinkSync(PID_FILE)
    return null
  }
}

function serverEnv(cfg: Config): NodeJS.ProcessEnv {
  return {
    ...process.env,
    NODE_ENV: "production",
    // libuv's threadpool (default 4) backs async DNS, fs and crypto. The poller
    // fans out many GitHub calls while git/fs work runs concurrently; with only
    // 4 threads, getaddrinfo for api.github.com queues behind that work and blows
    // past undici's 10s connect timeout ("Connect Timeout Error"). Give it room.
    UV_THREADPOOL_SIZE: process.env.UV_THREADPOOL_SIZE ?? "64",
    AUTH_TOKEN: cfg.token,
    PORT: String(cfg.port),
    HUXFLUX_DIR: DATA_DIR,
    DB_PATH: process.env.DB_PATH ?? path.join(DATA_DIR, "huxflux.db"),
    WORKSPACES_BASE: process.env.WORKSPACES_BASE ?? path.join(DATA_DIR, "workspaces"),
    ...(cfg.sandbox ? { SANDBOX_CONFIG: JSON.stringify(cfg.sandbox) } : {}),
    ...(cfg.proxyUrl ? { PROXY_URL: cfg.proxyUrl } : {}),
    ...(cfg.mcpServerName ? { MCP_SERVER_NAME: cfg.mcpServerName } : {}),
  }
}

// ── Connection string ─────────────────────────────────────────────────────────

function getActualPort(configPort: number): number {
  try {
    if (fs.existsSync(PORT_FILE)) {
      const p = parseInt(fs.readFileSync(PORT_FILE, "utf8").trim(), 10)
      if (!isNaN(p)) return p
    }
  } catch { /* fall through */ }
  return configPort
}

function connectionString(cfg: Config, host = "localhost"): string {
  return `huxflux://${host}:${getActualPort(cfg.port)}?token=${cfg.token}`
}

function getOutboundIp(): string {
  const allIpv4 = Object.values(os.networkInterfaces())
    .flat()
    .filter((i): i is os.NetworkInterfaceInfo =>
      i != null && !i.internal && (i.family === "IPv4" || (i.family as unknown) === 4)
    )
    .map((i) => i.address)
  // Prefer Tailscale CGNAT range (100.64.0.0/10) — works on macOS and Linux
  const tailscale = allIpv4.find((ip) => {
    const [a, b] = ip.split(".").map(Number)
    return a === 100 && b >= 64 && b <= 127
  })
  return tailscale ?? allIpv4[0] ?? "localhost"
}

async function printConnectInfo(cfg: Config, pid?: number) {
  const connStr = connectionString(cfg, getOutboundIp())
  console.info(`  Connection string (paste into Huxflux web app):`)
  console.info(`\n    ${connStr}\n`)
  try {
    // qrcode's QRCodeToStringOptions type omits `small`, but the runtime accepts it.
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const qr = await qrToString(connStr, { type: "terminal", small: true } as any)
    console.info(`  Scan to connect on mobile:\n`)
    console.info(qr)
  } catch { /* non-fatal */ }
  if (pid) console.info(`  PID:     ${pid}`)
  console.info(`  Mode:    ${isServiceInstalled() ? "service" : "standalone"}`)
  console.info(`  Logs:    ${LOG_FILE}`)
  console.info(`  Sandbox: ${sandboxStatus(cfg.sandbox)}`)
}

// ── Security disclaimer ───────────────────────────────────────────────────────

function printDisclaimer() {
  console.info(`
  ┌─ Security recommendations ────────────────────────────────────┐
  │                                                               │
  │  The auth token grants full shell access to this machine.     │
  │  Treat it like an SSH private key — keep it secret.           │
  │                                                               │
  │  1. Run as a dedicated non-root user                          │
  │     Claude can read/write any file your OS user can access.   │
  │     Use a separate low-privilege user for huxflux.            │
  │                                                               │
  │  2. Use Tailscale for encryption in transit                   │
  │     Tailscale (WireGuard) encrypts all traffic for free.      │
  │     Without it, your token and data travel in plaintext.      │
  │     https://tailscale.com                                     │
  │                                                               │
  │  3. Never expose your server port to the public internet      │
  │     Use Caddy for automatic TLS if you need public access:    │
  │     https://caddyserver.com/docs/quick-starts/reverse-proxy   │
  │                                                               │
  │  4. Beware prompt injection                                   │
  │     Malicious content in a repo (README, comments, fixtures)  │
  │     can instruct Claude to run commands. Only use repos you   │
  │     trust.                                                    │
  │                                                               │
  │  5. Sandbox the Claude subprocess  (Linux only)               │
  │     Run 'huxflux sandbox' to restrict file/binary access.     │
  │                                                               │
  │  6. Rotate the token if it leaks                              │
  │     huxflux token rotate && huxflux restart                   │
  │                                                               │
  │  7. Audit requests                                            │
  │     huxflux audit   — tail the request log                    │
  │                                                               │
  │  Run 'huxflux security' to see this again.                    │
  └───────────────────────────────────────────────────────────────┘
`.trimStart())
}

// ── Interactive sandbox setup ─────────────────────────────────────────────────

async function prompt(rl: readline.Interface, question: string): Promise<string> {
  return new Promise((resolve) => rl.question(question, resolve))
}

function printSandboxStatus(cfg: Config) {
  const sb = cfg.sandbox
  const firejail = isFirejailAvailable()

  console.info(`\nSandbox\n`)

  if (!sb?.enabled) {
    console.info(`  Status:  disabled`)
  } else if (os.platform() !== "linux") {
    console.info(`  Status:  unsupported on macOS`)
  } else if (!firejail) {
    console.info(`  Status:  enabled (firejail not installed — run: sudo apt install firejail)`)
  } else {
    console.info(`  Status:  active`)
  }

  const extras = sb?.allowedBinaries ?? []
  const builtins = ["git", "node", "claude", "sh", "bash", "curl"]
  console.info(`  Built-in binaries:  ${builtins.join(", ")}`)
  console.info(`  Extra binaries:     ${extras.length > 0 ? extras.join(", ") : "(none)"}`)
  console.info(`  Paths:              derived from registered repos + ${DATA_DIR}\n`)
  console.info(`Commands:`)
  console.info(`  huxflux sandbox add <bin> [bin...]   Allow extra binaries`)
  console.info(`  huxflux sandbox remove <bin>         Revoke a binary`)
  console.info(`  huxflux sandbox enable               Enable sandboxing`)
  console.info(`  huxflux sandbox disable              Disable sandboxing`)
  console.info(`  huxflux sandbox setup                Interactive first-time setup\n`)
}

async function cmdSandbox(sub?: string, ...rest: string[]) {
  const cfg = loadConfig()

  // No subcommand — show status
  if (!sub) {
    printSandboxStatus(cfg)
    return
  }

  if (sub === "add") {
    if (rest.length === 0) { console.error("Usage: huxflux sandbox add <bin> [bin...]"); process.exit(1) }
    const current = cfg.sandbox?.allowedBinaries ?? []
    const added = rest.filter((b) => !current.includes(b))
    if (added.length === 0) { console.info("Nothing to add — all listed binaries already allowed."); return }
    cfg.sandbox = { enabled: cfg.sandbox?.enabled ?? true, allowedBinaries: [...current, ...added] }
    saveConfig(cfg)
    console.info(`Added: ${added.join(", ")}`)
    console.info(`Allowed now: ${cfg.sandbox.allowedBinaries.join(", ")}`)
    console.info(`\nRestart to apply: huxflux restart`)
    return
  }

  if (sub === "remove") {
    if (rest.length === 0) { console.error("Usage: huxflux sandbox remove <bin>"); process.exit(1) }
    const current = cfg.sandbox?.allowedBinaries ?? []
    const next = current.filter((b) => !rest.includes(b))
    const removed = current.filter((b) => rest.includes(b))
    if (removed.length === 0) { console.info(`Not in allowed list: ${rest.join(", ")}`); return }
    cfg.sandbox = { enabled: cfg.sandbox?.enabled ?? true, allowedBinaries: next }
    saveConfig(cfg)
    console.info(`Removed: ${removed.join(", ")}`)
    console.info(`Allowed now: ${next.length > 0 ? next.join(", ") : "(none)"}`)
    console.info(`\nRestart to apply: huxflux restart`)
    return
  }

  if (sub === "enable") {
    cfg.sandbox = { enabled: true, allowedBinaries: cfg.sandbox?.allowedBinaries ?? [] }
    saveConfig(cfg)
    if (!isFirejailAvailable() && os.platform() === "linux") {
      console.info("Sandbox enabled — but firejail is not installed:")
      console.info("  sudo apt install firejail")
    } else {
      console.info("Sandbox enabled. Restart to apply: huxflux restart")
    }
    return
  }

  if (sub === "disable") {
    cfg.sandbox = { enabled: false, allowedBinaries: cfg.sandbox?.allowedBinaries ?? [] }
    saveConfig(cfg)
    console.info("Sandbox disabled. Restart to apply: huxflux restart")
    return
  }

  if (sub === "setup") {
    await cmdSandboxSetup(cfg)
    return
  }

  console.error(`Unknown sandbox subcommand: ${sub}`)
  printSandboxStatus(cfg)
  process.exit(1)
}

async function cmdSandboxSetup(cfg: Config) {
  if (os.platform() !== "linux") {
    console.info("Sandbox via firejail is only supported on Linux.")
    process.exit(0)
  }

  if (!isFirejailAvailable()) {
    console.info("\nfirejail is not installed:\n")
    console.info("  sudo apt install firejail     # Debian/Ubuntu")
    console.info("  sudo dnf install firejail     # Fedora/RHEL")
    console.info("  sudo pacman -S firejail       # Arch\n")
    process.exit(1)
  }

  const rl = readline.createInterface({ input: process.stdin, output: process.stdout })
  const existing = cfg.sandbox?.allowedBinaries ?? []

  console.info("\nhuxflux sandbox setup\n")
  console.info("Repo paths are automatic — derived from repos registered in the web app.")
  console.info(`Built-in: git, node, claude, sh, bash, curl`)
  if (existing.length > 0) console.info(`Currently allowed extras: ${existing.join(", ")}`)
  console.info("")

  const binsInput = await prompt(rl, "Extra CLIs to allow (comma-separated, or Enter for none):\n> ")
  rl.close()

  const allowedBinaries = binsInput.split(",").map((b) => b.trim()).filter(Boolean)

  cfg.sandbox = { enabled: true, allowedBinaries }
  saveConfig(cfg)

  console.info("\nSandbox configured:")
  console.info(`  Extra binaries: ${allowedBinaries.length > 0 ? allowedBinaries.join(", ") : "none"}`)
  console.info(`\nRestart to apply: huxflux restart\n`)
}

// ── Commands ──────────────────────────────────────────────────────────────────

interface StartResult { pid: number; port: number; cfg: Config }

async function startServer(opts?: { silent?: boolean }): Promise<StartResult> {
  const existing = getRunningPid()
  if (existing) {
    const cfg = loadConfig()
    const port = getActualPort(cfg.port)
    if (!opts?.silent) {
      console.info(`huxflux is already running  (PID ${existing})`)
      console.info(`  Status: huxflux status`)
      console.info(`  Logs:   huxflux logs`)
    }
    return { pid: existing, port, cfg }
  }

  // If the service was unloaded (by `huxflux stop`), regenerate the launcher
  // script + plist so they reflect the current CLI version, then re-load.
  if (isServiceInstalled()) {
    installSystemService()
    const cfg = loadConfig()
    const serviceDeadline = Date.now() + 8000
    while (!getRunningPid() && Date.now() < serviceDeadline) {
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 200)
    }
    const pid = getRunningPid()
    if (pid) {
      const port = getActualPort(cfg.port)
      return { pid, port, cfg }
    }
    // Service is installed but failed to start. Do NOT fall through to manual
    // spawn, which would create a duplicate process when launchd eventually
    // brings the service up.
    console.error("Service is installed but did not start in time.")
    console.error("Check logs: huxflux logs")
    console.error("Or disable the service and start manually: huxflux service disable && huxflux start")
    process.exit(1)
  }

  const cfg = loadConfig()

  if (!opts?.silent) {
    const isFirstStart = !cfg.disclaimerShown
    if (isFirstStart) {
      printDisclaimer()
      cfg.disclaimerShown = true
      saveConfig(cfg)
    }
  } else if (!cfg.disclaimerShown) {
    cfg.disclaimerShown = true
    saveConfig(cfg)
  }

  ensureDataDir()

  // Spawn the supervisor process which handles restart-on-crash
  const logFd = fs.openSync(LOG_FILE, "a")
  const child = spawn(process.execPath, [fileURLToPath(import.meta.url), "_supervisor"], {
    detached: true,
    stdio: ["ignore", logFd, logFd],
    env: serverEnv(cfg),
  })
  child.unref()
  fs.closeSync(logFd)

  if (!child.pid) {
    throw new Error("Failed to start server process")
  }

  fs.writeFileSync(PID_FILE, String(child.pid))

  // Wait for the server to bind and write its port file (up to 5s)
  const deadline = Date.now() + 5000
  while (!fs.existsSync(PORT_FILE) && Date.now() < deadline) {
    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 100)
  }

  const port = getActualPort(cfg.port)
  return { pid: child.pid, port, cfg }
}

async function cmdStart() {
  const { pid, cfg } = await startServer()

  console.info(`\nhuxflux started\n`)
  await printConnectInfo(cfg, pid)
  console.info(`\n  huxflux logs    — tail the server log`)
  console.info(`  huxflux crashes — tail the crash log`)
  console.info(`  huxflux restart — restart the server`)
  console.info(`  huxflux stop    — stop the server`)
  if (!cfg.sandbox?.enabled && os.platform() === "linux") {
    console.info(`\n  Tip: run 'huxflux sandbox' to restrict Claude's file access.`)
  }
  console.info("")
}

// ── Supervisor — restarts the server on crash ────────────────────────────────

function runSupervisor() {
  // Write our PID so `huxflux stop` can find us (covers both cmdStart and service launch)
  ensureDataDir()
  killStaleProcesses(process.pid)
  fs.writeFileSync(PID_FILE, String(process.pid))

  const MAX_RESTARTS = 5
  const RESTART_WINDOW_MS = 60_000
  const RESTART_DELAY_MS = 2_000
  const restartTimes: number[] = []
  let activeChild: ReturnType<typeof spawn> | null = null
  let binaryUpdated = false

  function logCrash(code: number | null, signal: string | null) {
    const timestamp = new Date().toISOString()
    const reason = signal ? `signal ${signal}` : `exit code ${code}`
    const line = `[${timestamp}] Server crashed (${reason})\n`
    fs.appendFileSync(CRASH_LOG, line)
  }

  // Watch for binary replacement (npm update with ignore-scripts).
  // Poll SERVER_ENTRY mtime every 30s. If it changes, ask the child to
  // restart once no agent turn is running (SIGUSR2). The server drains its
  // in-flight turns and exits on its own; killing it outright would cut every
  // running agent mid-turn and lose the text it was about to send.
  let lastBinaryMtime = 0
  try { lastBinaryMtime = fs.statSync(SERVER_ENTRY).mtimeMs } catch { /* ignore */ }
  const BINARY_POLL_MS = 30_000
  const binaryWatcher = setInterval(() => {
    try {
      const mtime = fs.statSync(SERVER_ENTRY).mtimeMs
      if (lastBinaryMtime > 0 && mtime !== lastBinaryMtime) {
        console.info("[supervisor] Binary updated on disk, restarting once running agents finish...")
        lastBinaryMtime = mtime
        binaryUpdated = true
        if (activeChild) activeChild.kill("SIGUSR2")
      }
    } catch { /* file temporarily missing during npm install */ }
  }, BINARY_POLL_MS)
  binaryWatcher.unref()

  let stopping = false

  function shutdown() {
    if (stopping) return
    stopping = true
    if (activeChild) activeChild.kill("SIGTERM")
    clearInterval(binaryWatcher)
    setTimeout(() => process.exit(0), 5000).unref()
  }

  process.on("SIGTERM", shutdown)
  process.on("SIGINT", shutdown)

  function startChild() {
    if (fs.existsSync(PORT_FILE)) {
      try { fs.unlinkSync(PORT_FILE) } catch { /* ignore */ }
    }
    try { lastBinaryMtime = fs.statSync(SERVER_ENTRY).mtimeMs } catch { /* ignore */ }

    // Re-read config.json on every (re)start so values the server takes from
    // its environment (MCP server name) apply without restarting the supervisor.
    const cfg = loadConfig()
    const env = { ...process.env }
    if (cfg.mcpServerName) env.MCP_SERVER_NAME = cfg.mcpServerName
    else delete env.MCP_SERVER_NAME
    const child = spawn(process.execPath, [SERVER_ENTRY], { stdio: "inherit", env })
    activeChild = child

    child.on("exit", (code, signal) => {
      activeChild = null

      if (stopping) {
        process.exit(0)
      }

      // Clean exit or signal forwarded from us. SIGUSR2 is the restart-when-
      // idle request; a server too old to handle it dies on the signal, which
      // is still a planned restart rather than a crash.
      if (code === 0 || signal === "SIGTERM" || signal === "SIGINT" || signal === "SIGUSR2") {
        if (binaryUpdated) {
          binaryUpdated = false
          console.info("[supervisor] Restarting with updated binary...")
          setTimeout(startChild, 1000)
          return
        }
        process.exit(0)
      }

      // Exit code 42 = planned restart after update (not a crash). Also the
      // normal exit of a SIGUSR2 restart-when-idle, so clear the update flag.
      if (code === 42) {
        binaryUpdated = false
        console.info("[supervisor] Server updated, restarting with new version...")
        setTimeout(startChild, 1000)
        return
      }

      logCrash(code, signal)
      console.error(`[supervisor] Server crashed (${signal ?? `code ${code}`}), restarting...`)

      const now = Date.now()
      restartTimes.push(now)
      while (restartTimes.length > 0 && restartTimes[0] < now - RESTART_WINDOW_MS) {
        restartTimes.shift()
      }

      if (restartTimes.length > MAX_RESTARTS) {
        const msg = `[${new Date().toISOString()}] Too many crashes (${MAX_RESTARTS} in ${RESTART_WINDOW_MS / 1000}s), giving up\n`
        fs.appendFileSync(CRASH_LOG, msg)
        console.error(`[supervisor] ${msg.trim()}`)
        process.exit(1)
      }

      setTimeout(startChild, RESTART_DELAY_MS)
    })
  }

  startChild()
}

function isServiceInstalled(): boolean {
  const platform = os.platform()
  if (platform === "darwin") {
    return fs.existsSync(path.join(os.homedir(), "Library", "LaunchAgents", "com.huxflux.server.plist"))
  }
  if (platform === "linux") {
    return fs.existsSync(path.join(os.homedir(), ".config", "systemd", "user", "huxflux.service"))
  }
  return false
}

function unloadService() {
  if (!isServiceInstalled()) return false
  const plat = os.platform()
  if (plat === "darwin") {
    spawnSync("launchctl", ["unload", path.join(os.homedir(), "Library", "LaunchAgents", "com.huxflux.server.plist")], { stdio: "pipe" })
  } else if (plat === "linux") {
    spawnSync("systemctl", ["--user", "stop", "huxflux"], { stdio: "pipe" })
  }
  return true
}

function listServerProcesses(): number[] {
  try {
    const result = spawnSync("pgrep", ["-f", "huxflux/dist/(index|cli)"], { encoding: "utf8", stdio: "pipe" })
    if (result.status !== 0 || !result.stdout) return []
    return result.stdout.trim().split("\n")
      .map((line) => parseInt(line, 10))
      // Skip ourselves and our parent: `_restart` runs as a child of the
      // `huxflux restart` CLI, which matches the pattern when run by path.
      .filter((pid) => !isNaN(pid) && pid !== process.pid && pid !== process.ppid)
  } catch {
    return [] // pgrep not available
  }
}

function killStaleProcesses(excludePid?: number) {
  for (const pid of listServerProcesses()) {
    if (pid === excludePid) continue
    try { process.kill(pid, "SIGTERM") } catch { /* already gone */ }
  }
}

interface StopResult { pid: number | null; serviceUnloaded: boolean }

function stopServer(): StopResult {
  const serviceUnloaded = unloadService()
  const pid = getRunningPid()
  if (pid) {
    try { process.kill(pid, "SIGTERM") } catch { /* already gone */ }
  }
  killStaleProcesses()
  if (fs.existsSync(PID_FILE)) try { fs.unlinkSync(PID_FILE) } catch { /* ignore */ }
  if (fs.existsSync(PORT_FILE)) try { fs.unlinkSync(PORT_FILE) } catch { /* ignore */ }
  return { pid, serviceUnloaded }
}

// The server drains running turns on SIGTERM (up to 7s), so the old process
// can hold the port for a while after `stopServer` returns.
function waitForServerExit(timeoutMs: number): boolean {
  const deadline = Date.now() + timeoutMs
  while (Date.now() < deadline) {
    if (listServerProcesses().length === 0) return true
    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 200)
  }
  return listServerProcesses().length === 0
}

function cmdStop() {
  const { pid, serviceUnloaded } = stopServer()
  if (pid) {
    console.info(`huxflux stopped  (PID ${pid})`)
  } else if (serviceUnloaded) {
    console.info("huxflux stopped")
  } else {
    console.info("huxflux is not running")
    process.exit(0)
  }
  if (serviceUnloaded) {
    console.info("Note: auto-start is now disabled. Run 'huxflux start' to restart, or re-run 'huxflux setup' to re-enable auto-start.")
  }
}

// Runs the stop + start sequence in a detached child with its cwd outside any
// worktree. When `huxflux restart` is run from an agent terminal, the old
// server kills that terminal's processes on shutdown; a child that outlives it
// still brings the new server up.
async function cmdRestart() {
  const pid = getRunningPid()
  console.info(pid ? `Restarting huxflux  (PID ${pid})...` : "huxflux was not running, starting it...")
  const logFd = fs.openSync(LOG_FILE, "a")
  const child = spawn(process.execPath, [fileURLToPath(import.meta.url), "_restart"], {
    detached: true,
    cwd: os.homedir(),
    stdio: ["ignore", logFd, logFd],
    env: process.env,
  })
  fs.closeSync(logFd)
  const code = await new Promise<number | null>((resolve) => child.on("exit", resolve))
  if (code !== 0) {
    console.error("Restart failed. Check: huxflux logs")
    console.error("Start the server again with: huxflux start")
    process.exit(1)
  }
  const cfg = loadConfig()
  const newPid = getRunningPid()
  console.info(`\nhuxflux restarted${newPid ? `  (PID ${newPid})` : ""}\n`)
  await printConnectInfo(cfg, newPid ?? undefined)
  console.info("")
}

async function runRestart() {
  const { pid } = stopServer()
  console.info(`[restart] Stopping huxflux${pid ? ` (PID ${pid})` : ""}`)
  // Wait even when no PID file was found: stopServer also SIGTERMs stale
  // processes, which may still hold the port while they drain.
  if (!waitForServerExit(15_000)) {
    console.error("[restart] The old server did not exit in time")
    process.exit(1)
  }
  // startServer re-installs and re-loads the service when one is installed,
  // so auto-start stays enabled across a restart.
  const { pid: newPid } = await startServer({ silent: true })
  console.info(`[restart] huxflux restarted (PID ${newPid})`)
}

async function cmdStatus() {
  const pid = getRunningPid()
  const cfg = loadConfig()

  if (!pid) {
    console.info("huxflux  stopped\n")
    console.info("Run 'huxflux start' to start the server.")
    return
  }

  console.info(`huxflux  running  (PID ${pid})`)
  console.info(`  Version: ${VERSION}`)
  console.info(`  Node.js: ${process.versions.node}${nodeMajor > 24 ? " (unsupported, use Node 22 LTS)" : ""}`)
  printEnvFileStatus()
  console.info("")
  await printConnectInfo(cfg)
}

// The env file the service launcher sources. Huxflux only reads its metadata.
function printEnvFileStatus() {
  const envFile = getServiceEnvFilePath(DATA_DIR)
  let mode: number
  try { mode = fs.statSync(envFile).mode } catch {
    console.info(`  Env file: none (create ${envFile} to set service env vars)`)
    return
  }
  const looseMode = (mode & 0o077) !== 0 ? `, readable by others: run chmod 600 ${envFile}` : ""
  console.info(`  Env file: ${envFile} (sourced by the background service${looseMode})`)
}

async function cmdAgent(args: string[]) {
  const cfg = loadConfig()
  await runAgentCommand(`http://localhost:${getActualPort(cfg.port)}`, cfg.token, args)
}

function cmdLogs() {
  if (!fs.existsSync(LOG_FILE)) {
    console.info("No logs yet. Start the server first: huxflux start")
    process.exit(1)
  }
  const tail = spawn("tail", ["-f", "-n", "100", LOG_FILE], { stdio: "inherit" })
  tail.on("close", (code) => process.exit(code ?? 0))
  process.on("SIGINT", () => { tail.kill(); process.exit(0) })
}

function cmdCrashes() {
  if (!fs.existsSync(CRASH_LOG)) {
    console.info("No crashes recorded.")
    process.exit(0)
  }
  const tail = spawn("tail", ["-f", "-n", "50", CRASH_LOG], { stdio: "inherit" })
  tail.on("close", (code) => process.exit(code ?? 0))
  process.on("SIGINT", () => { tail.kill(); process.exit(0) })
}

function cmdAudit() {
  const auditLog = path.join(DATA_DIR, "audit.log")
  if (!fs.existsSync(auditLog)) {
    console.info("No audit log yet. Start the server first: huxflux start")
    process.exit(1)
  }
  const tail = spawn("tail", ["-f", "-n", "50", auditLog], { stdio: "inherit" })
  tail.on("close", (code) => process.exit(code ?? 0))
  process.on("SIGINT", () => { tail.kill(); process.exit(0) })
}

function cmdToken(sub?: string) {
  const cfg = loadConfig()
  if (sub === "rotate") {
    cfg.token = crypto.randomBytes(32).toString("hex")
    saveConfig(cfg)
    console.info(`\nNew token generated.\n`)
    console.info(`  Update the web app with the new connection string:`)
    console.info(`\n    ${connectionString(cfg)}\n`)
    console.info(`  Restart to apply: huxflux restart\n`)
    return
  }
  console.info(cfg.token)
}

function cmdRestore(slot?: string) {
  const pid = getRunningPid()
  if (pid) {
    console.error("huxflux is running — stop it first: huxflux stop")
    process.exit(1)
  }

  // Pick backup slot
  const src = slot === "2" ? DB_BAK2 : DB_BAK
  const slotLabel = slot === "2" ? ".bak2 (older)" : ".bak (latest)"

  if (!fs.existsSync(src)) {
    console.error(`No backup found at ${src}`)
    process.exit(1)
  }

  const backupStat = fs.statSync(src)
  const age = Math.round((Date.now() - backupStat.mtimeMs) / 1000 / 60)
  const ageLabel = age < 60 ? `${age}m ago` : `${Math.round(age / 60)}h ago`

  console.info(`\nRestore from ${slotLabel}`)
  console.info(`  Source:  ${src}`)
  console.info(`  Created: ${backupStat.mtime.toISOString()}  (${ageLabel})`)
  if (fs.existsSync(DB_FILE)) {
    const dbStat = fs.statSync(DB_FILE)
    console.info(`  Current: ${DB_FILE}  (${Math.round((Date.now() - dbStat.mtimeMs) / 1000 / 60)}m old)`)
  }
  console.info("")

  const rl = readline.createInterface({ input: process.stdin, output: process.stdout })
  rl.question("Replace current database with this backup? [y/N] ", (answer) => {
    rl.close()
    if (answer.toLowerCase() !== "y") {
      console.info("Aborted.")
      process.exit(0)
    }

    // Save the current DB as a pre-restore snapshot before overwriting
    if (fs.existsSync(DB_FILE)) {
      fs.copyFileSync(DB_FILE, DB_FILE + ".pre-restore")
      console.info(`  Saved current DB → ${DB_FILE}.pre-restore`)
    }

    fs.copyFileSync(src, DB_FILE)
    console.info(`  Restored ${src} → ${DB_FILE}`)
    console.info("\nDone. Run 'huxflux start' to restart.\n")
  })
}

async function cmdReset() {
  const pid = getRunningPid()
  if (pid) {
    console.error("huxflux is running — stop it first: huxflux stop")
    process.exit(1)
  }

  console.info(`
  ┌─ WARNING: DESTRUCTIVE OPERATION ──────────────────────────────┐
  │                                                               │
  │  This will PERMANENTLY DELETE your entire database:           │
  │                                                               │
  │    • All agents and their conversation history                │
  │    • All repositories                                         │
  │    • All messages, tool calls, and file changes               │
  │    • All terminal history                                      │
  │    • All database backups (.bak, .bak2)                       │
  │    • All git worktrees in <WORKSPACES_BASE>                   │
  │                                                               │
  │  Note: git repos themselves are untouched, but you may need   │
  │  to run 'git worktree prune' in each repo afterward.          │
  │                                                               │
  │  This action CANNOT be undone.                                │
  │                                                               │
  └───────────────────────────────────────────────────────────────┘
  Data directory: ${DATA_DIR}
`.trimStart())

  const rl = readline.createInterface({ input: process.stdin, output: process.stdout })

  const a1 = await prompt(rl, "  Confirmation 1/3 — Do you want to erase all data? [y/N] ")
  if (a1.toLowerCase() !== "y") { rl.close(); console.info("\n  Aborted.\n"); process.exit(0) }

  const a2 = await prompt(rl, "  Confirmation 2/3 — Type \"yes\" to continue: ")
  if (a2 !== "yes") { rl.close(); console.info("\n  Aborted.\n"); process.exit(0) }

  const a3 = await prompt(rl, "  Confirmation 3/3 — Type \"huxflux\" to confirm the reset: ")
  rl.close()
  if (a3 !== "huxflux") { console.info("\n  Aborted.\n"); process.exit(0) }

  console.info("")
  for (const f of [DB_FILE, DB_BAK, DB_BAK2]) {
    if (fs.existsSync(f)) {
      fs.unlinkSync(f)
      console.info(`  Deleted ${f}`)
    }
  }
  if (fs.existsSync(WORKSPACES)) {
    fs.rmSync(WORKSPACES, { recursive: true, force: true })
    console.info(`  Deleted ${WORKSPACES}`)
  }
  console.info("\n  Reset complete. Run 'huxflux start' for a fresh instance.")
  console.info("  Tip: run 'git worktree prune' in each repo to remove stale refs.\n")
}

const WEB_APP_FALLBACK = "https://huxflux.netlify.app"

function cmdOpen(host?: string) {
  const cfg = loadConfig()
  const pid = getRunningPid()
  if (!pid) {
    console.info("huxflux is not running — start it first: huxflux start")
    process.exit(1)
  }
  const port = getActualPort(cfg.port)

  // Use local web UI if bundled, otherwise fall back to hosted app
  const webDistPath = path.join(path.dirname(fileURLToPath(import.meta.url)), "web", "index.html")
  let url: string
  if (fs.existsSync(webDistPath)) {
    url = `http://127.0.0.1:${port}`
    console.info(`Opening http://127.0.0.1:${port}`)
  } else {
    const conn = connectionString(cfg, host ?? "localhost")
    url = `${WEB_APP_FALLBACK}/?connect=${encodeURIComponent(conn)}`
    console.info(`Opening ${WEB_APP_FALLBACK}`)
  }
  const opener = process.platform === "darwin" ? "open" : process.platform === "win32" ? "start" : "xdg-open"
  spawnSync(opener, [url], { stdio: "inherit", shell: true })
}

function getUpdateChannel(): string {
  const settingsFile = path.join(DATA_DIR, "settings.json")
  try {
    const settings = JSON.parse(fs.readFileSync(settingsFile, "utf8"))
    if (settings.updateChannel === "beta") return "beta"
  } catch { /* missing or malformed */ }
  return "latest"
}

function cmdUpdate() {
  dropGithubPackagesPin()
  const tag = getUpdateChannel()
  const label = tag === "beta" ? " (beta channel)" : ""
  console.info(`\nUpdating huxflux${label} (current: ${VERSION})...\n`)
  let result = spawnSync(`npm install -g @minuthq/huxflux@${tag}`, [], { stdio: "inherit", shell: true, env: npmEnv() })
  if (result.status !== 0) {
    console.info("\nRetrying with sudo...")
    result = spawnSync(`sudo npm install -g @minuthq/huxflux@${tag}`, [], { stdio: "inherit", shell: true })
  }
  if (result.status !== 0) {
    console.error("\nUpdate failed. Run manually:")
    console.error(`  npm install -g @minuthq/huxflux@${tag}`)
    console.error(`  # or: sudo npm install -g @minuthq/huxflux@${tag}\n`)
    process.exit(result.status ?? 1)
  }
  console.info(`\nUpdate complete. Server will restart automatically.\n`)
}

function cmdRun() {
  const cfg = loadConfig()
  const child = spawn(process.execPath, [SERVER_ENTRY], {
    stdio: "inherit",
    env: serverEnv(cfg),
  })
  child.on("close", (code) => process.exit(code ?? 0))
}

// ── Setup wizard ─────────────────────────────────────────────────────────────

// Prompt for a proxy URL, persist it, and run the interactive sign-in so the
// connector's tokens are on disk before the server (re)starts. Shared by the
// setup wizard and the standalone `huxflux proxy` command. Returns true when the
// proxy was configured, false when the user cancelled.
async function runProxySetup(p: typeof import("@clack/prompts")): Promise<boolean> {
  const url = await p.text({
    message: "Proxy URL",
    placeholder: "wss://proxy.example.com",
    validate: (v) => {
      const t = v?.trim()
      if (!t) return "Enter a proxy URL (or press Ctrl+C to skip)"
      if (!/^wss?:\/\/.+/i.test(t)) return "Must start with ws:// or wss://"
      return undefined
    },
  })
  if (p.isCancel(url)) return false
  const proxyUrl = (url as string).trim()

  // Persist first so a later server start picks up PROXY_URL, then sign in so
  // the connector finds valid tokens and never has to prompt in the background.
  const cfg = loadConfig()
  cfg.proxyUrl = proxyUrl
  saveConfig(cfg)

  let s: ReturnType<typeof p.spinner> | undefined
  try {
    const email = await authenticateProxy(proxyUrl, (signInUrl) => {
      p.note(signInUrl, "Open this URL in your browser to authorize this server")
      s = p.spinner()
      s.start("Waiting for you to authorize in the browser...")
    })
    s?.stop(email ? `Signed in as ${email}` : "Signed in to proxy")
    return true
  } catch (err) {
    s?.stop("Proxy sign-in failed")
    p.log.error((err as Error).message || "Unknown error")
    // Keep the URL saved so the user can retry with 'huxflux proxy'.
    return false
  }
}

async function cmdSetup() {
  const p = await import("@clack/prompts")

  console.info("")
  p.intro("Huxflux Setup")

  // ── Detect environment ──
  const serverRunning = getRunningPid() !== null
  const connectionFile = path.join(DATA_DIR, "connection.json")
  const dbExists = fs.existsSync(path.join(DATA_DIR, "huxflux.db"))
  const platform = os.platform()
  const arch = os.arch()

  // Headless detection: SSH, Docker, no display, or CI
  const isHeadless = !!(
    process.env.SSH_CONNECTION ||
    process.env.SSH_TTY ||
    fs.existsSync("/.dockerenv") ||
    process.env.container === "docker" ||
    process.env.CI ||
    (platform === "linux" && !process.env.DISPLAY && !process.env.WAYLAND_DISPLAY)
  )

  const desktopPaths = [
    "/Applications/Huxflux.app",
    path.join(os.homedir(), "Applications", "Huxflux.app"),
    path.join(os.homedir(), ".local", "bin", "Huxflux.AppImage"),
  ]
  const hasDesktop = !isHeadless && desktopPaths.some(dp => fs.existsSync(dp))
  const canInstallDesktop = !isHeadless && (platform === "darwin" || platform === "linux")

  const platformLabel = platform === "darwin" ? `macOS ${arch === "arm64" ? "Apple Silicon" : "Intel"}`
    : platform === "linux" ? "Linux x86_64" : platform === "win32" ? "Windows" : platform
  const envLabel = isHeadless
    ? (process.env.SSH_CONNECTION ? "Remote (SSH)" : fs.existsSync("/.dockerenv") ? "Docker" : "Headless")
    : "Local"

  p.log.info(`Platform:    ${platformLabel}`)
  p.log.info(`Environment: ${envLabel}`)
  p.log.info(`Data:        ${DATA_DIR}`)

  if (serverRunning) p.log.success("Server:      running")
  else if (dbExists)  p.log.info("Server:      stopped")
  else                p.log.info("Server:      not installed")

  if (isHeadless) {
    p.log.info("Desktop:     n/a (headless)")
  } else if (hasDesktop) {
    p.log.success("Desktop:     installed")
  } else {
    p.log.info("Desktop:     not installed")
  }

  // ── Already set up ──
  if (serverRunning && (hasDesktop || isHeadless)) {
    const conn = fs.existsSync(connectionFile)
      ? JSON.parse(fs.readFileSync(connectionFile, "utf-8"))
      : null

    p.log.success("Everything is already set up!")
    if (conn) {
      p.log.info(`Server: ${conn.url}`)
      if (isHeadless) {
        const connStr = connectionString(loadConfig())
        p.log.message(`\n  Connect from another device:\n\n    ${connStr}\n`)
        try {
          const qr = await qrToString(connStr, { type: "terminal", small: true })
          console.info(qr)
        } catch { /* QR generation is best-effort */ }
      }
    }
    p.outro("Run 'huxflux status' for details, or 'huxflux update' to check for updates.")
    return
  }

  // ── Component selection ──
  const options: { value: string; label: string; hint: string }[] = []
  if (!serverRunning) {
    options.push({
      value: "server",
      label: "Server",
      hint: dbExists ? "restart" : "API, database, and web UI",
    })
  }
  if (canInstallDesktop && !hasDesktop) {
    options.push({ value: "desktop", label: "Desktop app", hint: platformLabel })
  }

  if (options.length === 0) {
    p.outro("Nothing to install. Run 'huxflux status' for server details.")
    return
  }

  const components = await p.multiselect({
    message: "What would you like to install?",
    options,
    initialValues: options.map(o => o.value),
    required: false,
  })

  if (p.isCancel(components)) {
    p.cancel("Setup cancelled.")
    process.exit(0)
  }

  const selected = components as string[]

  // ── Server setup ──
  if (selected.includes("server")) {
    // Ask about auto-start first, before starting anything
    const canService = platform === "darwin" || platform === "linux"
    let wantsService = false
    if (canService) {
      const installService = await p.confirm({ message: "Start automatically on login? (you can always run 'huxflux start' manually)" })
      if (p.isCancel(installService)) { p.cancel("Setup cancelled."); process.exit(0) }
      wantsService = !!installService
    }

    // Optional: reach this server over the Internet through a public proxy.
    // Configure it before the server starts so it comes up already tunneling.
    const wantsProxy = await p.confirm({
      message: "Reach this server over the Internet through a proxy? (optional)",
      initialValue: false,
    })
    if (p.isCancel(wantsProxy)) { p.cancel("Setup cancelled."); process.exit(0) }
    if (wantsProxy) {
      await runProxySetup(p)
    }

    const s = p.spinner()

    if (wantsService) {
      // Install service, which starts the server via the supervisor
      s.start("Installing service and starting server...")
      try {
        installSystemService()
      } catch (err) {
        s.stop("Could not install service")
        p.log.warning((err as Error).message)
        p.log.info("Starting manually instead...")
        try {
          await startServer({ silent: true })
        } catch (startErr) {
          p.log.error((startErr as Error).message || "Failed to start server")
        }
      }
    } else {
      s.start("Starting server...")
      try {
        await startServer({ silent: true })
      } catch (err) {
        s.stop("Failed to start server")
        p.log.error((err as Error).message || "Unknown error")
      }
    }

    // Wait for connection.json (server writes it once it binds a port)
    for (let i = 0; i < 30; i++) {
      if (fs.existsSync(connectionFile)) break
      await new Promise(r => setTimeout(r, 500))
    }

    if (fs.existsSync(connectionFile)) {
      const conn = JSON.parse(fs.readFileSync(connectionFile, "utf-8"))
      s.stop("Server is running")
      p.log.success(`${conn.url}`)
      if (wantsService) {
        p.log.info("Auto-start on login enabled")
      }
    } else {
      s.stop("Server started")
      p.log.info("Run 'huxflux logs' if something looks off")
    }

    // On headless: show connection string + QR for remote access
    if (isHeadless) {
      const cfg = loadConfig()
      const connStr = connectionString(cfg, getOutboundIp())
      p.log.step("Connect from another device:")
      p.log.message(`\n    ${connStr}\n`)
      try {
        const qr = await qrToString(connStr, { type: "terminal", small: true })
        console.info(qr)
      } catch { /* QR generation is best-effort */ }
    }
  }

  // ── Install desktop (only on local machines with a display) ──
  if (selected.includes("desktop")) {
    const s = p.spinner()
    s.start("Fetching latest desktop release...")

    try {
      const channel = getUpdateChannel()
      const repo = "MinutHQ/huxflux"

      // Find the latest release with desktop artifacts by checking direct download URLs.
      // This avoids the GitHub API (which has rate limits for unauthenticated requests).
      // Strategy: try the updater manifest from the latest release, fall back to GitHub API.
      let desktopVersion: string | null = null

      const manifestName = channel === "beta" ? "latest-beta.json" : "latest.json"

      // Both manifests are carried forward on every stable release, so /releases/latest/download/ works
      // for both channels. Fall back to the GitHub API if the direct URL fails.
      const manifestUrl = `https://github.com/${repo}/releases/latest/download/${manifestName}`
      const manifestRes = await fetch(manifestUrl, { redirect: "follow" })
      if (manifestRes.ok) {
        const manifest = await manifestRes.json() as { version: string }
        desktopVersion = manifest.version
      } else {
        const apiUrl = `https://api.github.com/repos/${repo}/releases?per_page=10`
        const apiRes = await fetch(apiUrl, { headers: { Accept: "application/vnd.github+json" } })
        if (apiRes.ok) {
          const releases = await apiRes.json() as Array<{ prerelease: boolean; tag_name: string; assets: Array<{ name: string }> }>
          const match = channel === "beta"
            ? releases.find(r => r.prerelease && r.assets.some(a => a.name === manifestName))
            : releases.find(r => !r.prerelease && r.assets.some(a => a.name === manifestName))
          if (match) desktopVersion = match.tag_name.replace(/^v/, "")
        }
      }

      if (!desktopVersion) throw new Error("No desktop release found")

      const platformKey = platform === "darwin"
        ? (arch === "arm64" ? "darwin-aarch64" : "darwin-x86_64")
        : platform === "linux" ? "linux-x86_64" : null

      const tag = `v${desktopVersion}`
      const baseUrl = `https://github.com/${repo}/releases/download/${tag}`
      const installUrls: Record<string, string> = {
        "darwin-aarch64": `${baseUrl}/Huxflux-macos-arm.dmg`,
        "darwin-x86_64": `${baseUrl}/Huxflux-macos-intel.dmg`,
        "linux-x86_64": `${baseUrl}/Huxflux-linux-x86_64.AppImage`,
      }

      if (platformKey && installUrls[platformKey]) {
        const downloadUrl = installUrls[platformKey]
        s.stop(`Found desktop v${desktopVersion}`)

        if (platform === "darwin") {
          const installDesktop = await p.confirm({ message: `Install Huxflux Desktop v${desktopVersion}?` })
          if (!p.isCancel(installDesktop) && installDesktop) {
            const ds = p.spinner()
            ds.start("Downloading...")

            try {
              const tmpDir = path.join(os.tmpdir(), `huxflux-desktop-${Date.now()}`)
              fs.mkdirSync(tmpDir, { recursive: true })
              const dmgPath = path.join(tmpDir, "Huxflux.dmg")

              const dlRes = await fetch(downloadUrl, { redirect: "follow" })
              if (!dlRes.ok) throw new Error(`Download failed: HTTP ${dlRes.status}`)
              const buffer = Buffer.from(await dlRes.arrayBuffer())
              if (buffer.length < 100_000) throw new Error(`Download too small (${buffer.length} bytes), likely not a valid DMG`)
              fs.writeFileSync(dmgPath, buffer)
              ds.message(`Downloaded ${(buffer.length / 1024 / 1024).toFixed(1)} MB, mounting...`)

              // Clear all extended attributes so macOS doesn't block the DMG
              spawnSync("xattr", ["-c", dmgPath], { stdio: "pipe" })

              // Detach any stale Huxflux volumes from previous attempts
              try {
                const volumes = fs.readdirSync("/Volumes").filter(v => v.startsWith("Huxflux"))
                for (const v of volumes) spawnSync("hdiutil", ["detach", `/Volumes/${v}`, "-quiet", "-force"], { stdio: "pipe" })
              } catch { /* best-effort detach */ }

              const mountResult = spawnSync("hdiutil", ["attach", dmgPath, "-nobrowse"], { encoding: "utf-8", stdio: "pipe" })
              const mountLine = (mountResult.stdout || "").split("\n").find((l: string) => l.includes("/Volumes/"))
              const mountPoint = mountLine?.trim().split("\t").pop()?.trim()

              if (mountPoint) {
                const appName = fs.readdirSync(mountPoint).find(f => f.endsWith(".app"))
                if (appName) {
                  const dest = `/Applications/${appName}`
                  if (fs.existsSync(dest)) spawnSync("rm", ["-rf", dest], { stdio: "pipe" })
                  spawnSync("cp", ["-R", path.join(mountPoint, appName), dest], { stdio: "pipe" })
                  spawnSync("hdiutil", ["detach", mountPoint, "-quiet"], { stdio: "pipe" })
                  // Remove quarantine flag (app is unsigned, macOS blocks downloaded apps)
                  spawnSync("xattr", ["-rd", "com.apple.quarantine", dest], { stdio: "pipe" })
                  ds.stop("Desktop installed")
                  p.log.success(`Installed to /Applications/${appName}`)

                  const openApp = await p.confirm({ message: "Open it now?" })
                  if (!p.isCancel(openApp) && openApp) {
                    spawnSync("open", [dest], { stdio: "pipe" })
                    p.log.success("Launched — it will connect to your local server automatically")
                  }
                } else {
                  spawnSync("hdiutil", ["detach", mountPoint, "-quiet"], { stdio: "pipe" })
                  ds.stop("Install failed")
                  p.log.warning("Could not find .app in DMG")
                }
              } else {
                ds.stop("Mount failed")
                const mountErr = (mountResult.stderr || "").trim()
                p.log.warning(`Could not mount DMG${mountErr ? `: ${mountErr}` : ""}`)
                p.log.info(`DMG saved at: ${dmgPath} (${(buffer.length / 1024 / 1024).toFixed(1)} MB)`)
                p.log.info("Try manually: hdiutil attach " + dmgPath)
                return
              }

              try { fs.rmSync(tmpDir, { recursive: true }) } catch { /* tmp cleanup is best-effort */ }
            } catch (dlErr) {
              ds.stop("Download failed")
              p.log.error((dlErr as Error).message)
              p.log.info(`Download manually: ${downloadUrl}`)
            }
          }
        } else if (platform === "linux") {
          const installDesktop = await p.confirm({ message: `Install Huxflux Desktop v${desktopVersion}?` })
          if (!p.isCancel(installDesktop) && installDesktop) {
            const ds = p.spinner()
            ds.start("Downloading...")

            try {
              const tmpDir = path.join(os.tmpdir(), `huxflux-desktop-${Date.now()}`)
              fs.mkdirSync(tmpDir, { recursive: true })
              const appImagePath = path.join(tmpDir, "Huxflux.AppImage")

              const dlRes = await fetch(downloadUrl)
              const buffer = Buffer.from(await dlRes.arrayBuffer())
              fs.writeFileSync(appImagePath, buffer)

              // Install to ~/.local/bin (user-writable, usually on PATH)
              const localBin = path.join(os.homedir(), ".local", "bin")
              fs.mkdirSync(localBin, { recursive: true })
              const dest = path.join(localBin, "Huxflux.AppImage")
              fs.copyFileSync(appImagePath, dest)
              fs.chmodSync(dest, 0o755)
              ds.stop("Desktop installed")
              p.log.success(`Installed to ${dest}`)

              // Create a .desktop entry for app launchers
              const desktopDir = path.join(os.homedir(), ".local", "share", "applications")
              fs.mkdirSync(desktopDir, { recursive: true })
              const desktopEntry = `[Desktop Entry]
Name=Huxflux
Exec=${dest}
Type=Application
Categories=Development;
Comment=AI Agent Orchestrator
Terminal=false
`
              fs.writeFileSync(path.join(desktopDir, "huxflux.desktop"), desktopEntry)
              p.log.info("Desktop entry created for app launchers")

              const openApp = await p.confirm({ message: "Open it now?" })
              if (!p.isCancel(openApp) && openApp) {
                spawn(dest, [], { detached: true, stdio: "ignore" }).unref()
                p.log.success("Launched — it will connect to your local server automatically")
              }

              try { fs.rmSync(tmpDir, { recursive: true }) } catch { /* tmp cleanup is best-effort */ }
            } catch (dlErr) {
              ds.stop("Download failed")
              p.log.error((dlErr as Error).message)
              p.log.info(`Download manually: ${downloadUrl}`)
            }
          }
        } else {
          p.log.info(`Download: ${downloadUrl}`)
          p.log.info("The desktop app will auto-connect to your local server.")
        }
      } else {
        s.stop("No desktop build for this platform")
        p.log.info("Use the web UI instead: open the server URL in your browser")
      }
    } catch (err) {
      s.stop("Could not fetch release info")
      p.log.error((err as Error).message)
      p.log.info("Check: https://github.com/MinutHQ/huxflux/releases")
    }
  }

  // ── Summary ──
  console.info("")
  p.log.warning("The auth token grants shell access to this machine. Treat it like an SSH key.")
  p.log.info("Run 'huxflux security' for details.")
  console.info("")
  p.log.step("Useful commands:")
  p.log.info("huxflux status   Connection info and server URL")
  p.log.info("huxflux logs     Tail the server log")
  p.log.info("huxflux stop     Stop the server")
  p.log.info("huxflux restart  Restart the server")
  p.log.info("huxflux update   Update to the latest version")

  // Build a helpful outro based on what was installed
  const hasServer = selected.includes("server")
  const installedDesktop = selected.includes("desktop")
  if (hasServer && !installedDesktop) {
    const cfg = loadConfig()
    const port = getActualPort(cfg.port)
    p.outro(`You're all set! Open http://127.0.0.1:${port} in your browser to get started.`)
  } else if (installedDesktop) {
    p.outro("You're all set! Open the desktop app to get started.")
  } else {
    p.outro("You're all set!")
  }
}

// ── Data management ──────────────────────────────────────────────────────────

async function cmdData(action?: string, direction?: string) {
  const p = await import("@clack/prompts")

  const prodDb = path.join(DATA_DIR, "huxflux.db")
  const devDb = path.join(DATA_DIR, "huxflux-dev.db")

  if (action === "copy") {
    if (direction === "dev-to-prod") {
      if (!fs.existsSync(devDb)) {
        console.error("Dev database not found:", devDb)
        process.exit(1)
      }

      p.intro("Copy dev data to production")
      p.log.warning("This will REPLACE your production database with dev data!")

      const confirm1 = await p.confirm({ message: "Are you sure? This is destructive." })
      if (p.isCancel(confirm1) || !confirm1) { p.cancel("Cancelled"); process.exit(0) }

      const confirm2 = await p.confirm({ message: "All production data will be lost. Continue?" })
      if (p.isCancel(confirm2) || !confirm2) { p.cancel("Cancelled"); process.exit(0) }

      const confirm3 = await p.confirm({ message: "Final confirmation. Type Y to proceed." })
      if (p.isCancel(confirm3) || !confirm3) { p.cancel("Cancelled"); process.exit(0) }

      // Stop server if running
      const pid = getRunningPid()
      if (pid) {
        p.log.info("Stopping server first...")
        process.kill(pid, "SIGTERM")
        await new Promise(r => setTimeout(r, 2000))
      }

      // Backup current prod
      if (fs.existsSync(prodDb)) {
        const backup = prodDb + ".pre-copy-bak"
        fs.copyFileSync(prodDb, backup)
        p.log.info(`Backed up production DB to ${backup}`)
      }

      // Copy
      fs.copyFileSync(devDb, prodDb)
      p.log.success("Dev data copied to production")
      p.outro("Done. Start the server with 'huxflux start' — migrations will run automatically.")

    } else if (direction === "prod-to-dev") {
      if (!fs.existsSync(prodDb)) {
        console.error("Production database not found:", prodDb)
        process.exit(1)
      }

      p.intro("Copy production data to dev")

      const confirm = await p.confirm({ message: "This will replace your dev database. Continue?" })
      if (p.isCancel(confirm) || !confirm) { p.cancel("Cancelled"); process.exit(0) }

      if (fs.existsSync(devDb)) {
        const backup = devDb + ".pre-copy-bak"
        fs.copyFileSync(devDb, backup)
        p.log.info(`Backed up dev DB to ${backup}`)
      }

      fs.copyFileSync(prodDb, devDb)
      p.log.success("Production data copied to dev")
      p.outro("Done. Run 'pnpm dev' to start with the copied data.")

    } else {
      console.error("Usage: huxflux data copy [dev-to-prod|prod-to-dev]")
      process.exit(1)
    }
  } else {
    console.info(`
huxflux data — Manage databases

Usage:
  huxflux data copy dev-to-prod    Copy dev database to production (destructive, 3 confirmations)
  huxflux data copy prod-to-dev    Copy production database to dev
`)
  }
}

// ── System service ───────────────────────────────────────────────────────────

function installSystemService() {
  const platform = os.platform()
  const cfg = loadConfig()

  // Exec this exact Node and CLI script rather than a `huxflux` bin looked up
  // on PATH: `which` would pick whatever Node is active in the caller's shell,
  // and the bin shim is not always next to the Node binary (see serviceLauncher).
  const supervisor = resolveSupervisorCommand(process.execPath, fileURLToPath(import.meta.url))
  // Ends with sourcing the user-owned env file (never written by huxflux), so
  // settings there survive the launcher being regenerated on every update.
  const launcherTail = buildLauncherTail(getServiceEnvFilePath(DATA_DIR), supervisor)

  // Build a PATH that includes nvm shims, homebrew, and standard dirs.
  // Capture the user's current PATH at install time so the service inherits
  // all tool locations (homebrew, fnm, mise, custom prefixes, etc.).
  const nvmDir = process.env.NVM_DIR || path.join(os.homedir(), ".nvm")
  const currentNodeBin = path.dirname(supervisor.nodeBin)
  const knownPaths = [
    currentNodeBin,
    `${nvmDir}/current/bin`,
    `${os.homedir()}/.volta/bin`,
    `${os.homedir()}/.local/bin`,
    "/opt/homebrew/bin",
    "/opt/homebrew/sbin",
    "/usr/local/bin",
    "/usr/bin",
    "/bin",
  ]
  const currentPath = (process.env.PATH ?? "").split(":").filter(Boolean)
  const servicePath = [...new Set([...knownPaths, ...currentPath])].join(":")

  if (platform === "darwin") {
    // macOS: LaunchAgent (runs as current user, starts on login)
    // Uses a shell wrapper so it picks up the current nvm Node version
    const plistDir = path.join(os.homedir(), "Library", "LaunchAgents")
    fs.mkdirSync(plistDir, { recursive: true })

    // Write a launcher script that sources nvm before running huxflux
    const launcherPath = path.join(DATA_DIR, "huxflux-server.sh")
    const launcherContent = [
      `#!/bin/bash`,
      `# Pick up the user's live PATH from their login shell so tools installed`,
      `# after service setup (homebrew packages, npm globals) are found on restart.`,
      `# grep filters out shell banner/MOTD noise; only keep colon-separated path lines.`,
      `LIVE_PATH="$(/bin/zsh -l -c 'printf "%s" "$PATH"' 2>/dev/null || /bin/bash -l -c 'printf "%s" "$PATH"' 2>/dev/null)"`,
      `[ -n "$LIVE_PATH" ] && export PATH="$LIVE_PATH:$PATH"`,
      `export NODE_ENV=production`,
      `export AUTH_TOKEN="${cfg.token}"`,
      `export PORT="${cfg.port}"`,
      `export HUXFLUX_DIR="${DATA_DIR}"`,
      `export DB_PATH="${path.join(DATA_DIR, "huxflux.db")}"`,
      `export WORKSPACES_BASE="${path.join(DATA_DIR, "workspaces")}"`,
      ...(cfg.proxyUrl ? [`export PROXY_URL="${cfg.proxyUrl}"`] : []),
      ...(process.env.GITHUB_TOKEN ? [`export GITHUB_TOKEN="${process.env.GITHUB_TOKEN}"`] : []),
      ...launcherTail,
    ].join("\n")
    fs.writeFileSync(launcherPath, launcherContent, { mode: 0o755 })

    const plistPath = path.join(plistDir, "com.huxflux.server.plist")
    const plist = `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>com.huxflux.server</string>
  <key>ProgramArguments</key>
  <array>
    <string>${launcherPath}</string>
  </array>
  <key>EnvironmentVariables</key>
  <dict>
    <key>PATH</key>
    <string>${servicePath}</string>
  </dict>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
  <key>StandardOutPath</key>
  <string>${path.join(DATA_DIR, "server.log")}</string>
  <key>StandardErrorPath</key>
  <string>${path.join(DATA_DIR, "server.log")}</string>
</dict>
</plist>`
    fs.writeFileSync(plistPath, plist)
    spawnSync("launchctl", ["load", plistPath], { stdio: "pipe" })

  } else if (platform === "linux") {
    // Linux: systemd user service running the supervisor via shell wrapper
    const serviceDir = path.join(os.homedir(), ".config", "systemd", "user")
    fs.mkdirSync(serviceDir, { recursive: true })

    // Write launcher script that sources the user's live PATH + nvm
    const launcherPath = path.join(DATA_DIR, "huxflux-server.sh")
    const launcherContent = [
      `#!/bin/bash`,
      `LIVE_PATH="$(/bin/bash -l -c 'printf "%s" "$PATH"' 2>/dev/null || /bin/zsh -l -c 'printf "%s" "$PATH"' 2>/dev/null)"`,
      `[ -n "$LIVE_PATH" ] && export PATH="$LIVE_PATH:$PATH"`,
      `export NODE_ENV=production`,
      `export AUTH_TOKEN="${cfg.token}"`,
      `export PORT="${cfg.port}"`,
      `export HUXFLUX_DIR="${DATA_DIR}"`,
      `export DB_PATH="${path.join(DATA_DIR, "huxflux.db")}"`,
      `export WORKSPACES_BASE="${path.join(DATA_DIR, "workspaces")}"`,
      ...(cfg.proxyUrl ? [`export PROXY_URL="${cfg.proxyUrl}"`] : []),
      ...(process.env.GITHUB_TOKEN ? [`export GITHUB_TOKEN="${process.env.GITHUB_TOKEN}"`] : []),
      ...launcherTail,
    ].join("\n")
    fs.writeFileSync(launcherPath, launcherContent, { mode: 0o755 })

    const systemdServicePath = path.join(serviceDir, "huxflux.service")
    const service = `[Unit]
Description=Huxflux Server
After=network.target

[Service]
Type=simple
ExecStart=${launcherPath}
Environment=PATH=${servicePath}
Restart=on-failure
RestartSec=5

[Install]
WantedBy=default.target
`
    fs.writeFileSync(systemdServicePath, service)
    spawnSync("systemctl", ["--user", "daemon-reload"], { stdio: "pipe" })
    spawnSync("systemctl", ["--user", "enable", "huxflux"], { stdio: "pipe" })
    spawnSync("systemctl", ["--user", "start", "huxflux"], { stdio: "pipe" })
    // Enable lingering so service runs even when user is not logged in
    spawnSync("loginctl", ["enable-linger", os.userInfo().username], { stdio: "pipe" })
  } else {
    throw new Error(`System services not supported on ${platform}`)
  }
}

function removeSystemService() {
  const platform = os.platform()

  if (platform === "darwin") {
    const plistPath = path.join(os.homedir(), "Library", "LaunchAgents", "com.huxflux.server.plist")
    if (fs.existsSync(plistPath)) {
      spawnSync("launchctl", ["unload", plistPath], { stdio: "pipe" })
      fs.unlinkSync(plistPath)
    }
  } else if (platform === "linux") {
    spawnSync("systemctl", ["--user", "stop", "huxflux"], { stdio: "pipe" })
    spawnSync("systemctl", ["--user", "disable", "huxflux"], { stdio: "pipe" })
    const servicePath = path.join(os.homedir(), ".config", "systemd", "user", "huxflux.service")
    if (fs.existsSync(servicePath)) fs.unlinkSync(servicePath)
    spawnSync("systemctl", ["--user", "daemon-reload"], { stdio: "pipe" })
  }
}

// ── Service management ───────────────────────────────────────────────────────

function cmdService(sub?: string) {
  if (sub === "enable") {
    if (isServiceInstalled()) {
      console.info("Auto-start is already enabled.")
      return
    }
    const wasRunning = getRunningPid()
    if (wasRunning) {
      console.info("Stopping current server to switch to service mode...")
      try { process.kill(wasRunning, "SIGTERM") } catch { /* gone */ }
      killStaleProcesses()
      if (fs.existsSync(PID_FILE)) try { fs.unlinkSync(PID_FILE) } catch { /* ignore */ }
      if (fs.existsSync(PORT_FILE)) try { fs.unlinkSync(PORT_FILE) } catch { /* ignore */ }
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 1000)
    }
    installSystemService()
    const deadline = Date.now() + 8000
    while (!getRunningPid() && Date.now() < deadline) {
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 200)
    }
    const pid = getRunningPid()
    if (pid) {
      console.info(`Auto-start enabled. Server running (PID ${pid}).`)
    } else {
      console.info("Auto-start enabled. Server is starting...")
    }
  } else if (sub === "disable") {
    if (!isServiceInstalled()) {
      console.info("Auto-start is not enabled.")
      return
    }
    removeSystemService()
    if (fs.existsSync(PID_FILE)) try { fs.unlinkSync(PID_FILE) } catch { /* ignore */ }
    if (fs.existsSync(PORT_FILE)) try { fs.unlinkSync(PORT_FILE) } catch { /* ignore */ }
    console.info("Auto-start disabled. Server stopped.")
    console.info("Run 'huxflux start' to start manually.")
  } else if (sub === "status") {
    console.info(isServiceInstalled() ? "Auto-start: enabled" : "Auto-start: disabled")
  } else {
    console.info("Usage:")
    console.info("  huxflux service enable   — start on login")
    console.info("  huxflux service disable  — manual start only")
    console.info("  huxflux service status   — check current mode")
  }
}

// ── Post-install restart ────────────────────────────────────────────────────

function cmdPostinstall() {
  // The server is installing its own update and restarts itself once idle.
  // Stopping it here would also kill the npm install that is running us.
  if (process.env.HUXFLUX_SELF_UPDATE === "1") return
  const pid = getRunningPid()
  if (!pid) return
  console.info(`Restarting server after update (PID ${pid})...`)
  try { process.kill(pid, "SIGTERM") } catch { /* gone */ }
  killStaleProcesses()
  if (fs.existsSync(PID_FILE)) try { fs.unlinkSync(PID_FILE) } catch { /* ignore */ }
  if (fs.existsSync(PORT_FILE)) try { fs.unlinkSync(PORT_FILE) } catch { /* ignore */ }
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 1500)
  if (isServiceInstalled()) {
    const plat = os.platform()
    if (plat === "darwin") {
      spawnSync("launchctl", ["unload", path.join(os.homedir(), "Library", "LaunchAgents", "com.huxflux.server.plist")], { stdio: "pipe" })
      installSystemService()
    } else if (plat === "linux") {
      spawnSync("systemctl", ["--user", "restart", "huxflux"], { stdio: "pipe" })
    }
    console.info("Service restarted with new version.")
  } else {
    const cfg = loadConfig()
    const logFd = fs.openSync(LOG_FILE, "a")
    const child = spawn(process.execPath, [fileURLToPath(import.meta.url), "_supervisor"], {
      detached: true,
      stdio: ["ignore", logFd, logFd],
      env: serverEnv(cfg),
    })
    child.unref()
    fs.closeSync(logFd)
    if (child.pid) {
      fs.writeFileSync(PID_FILE, String(child.pid))
      console.info(`Server restarted (PID ${child.pid}).`)
    }
  }
}

// ── Uninstall ────────────────────────────────────────────────────────────────

async function cmdUninstall() {
  const p = await import("@clack/prompts")

  console.info("")
  p.intro("Uninstall Huxflux")

  // Detect what's installed
  const pid = getRunningPid()
  const desktopPaths = [
    "/Applications/Huxflux.app",
    path.join(os.homedir(), "Applications", "Huxflux.app"),
    path.join(os.homedir(), ".local", "bin", "Huxflux.AppImage"),
  ]
  const desktopPath = desktopPaths.find(dp => fs.existsSync(dp))
  const dataExists = fs.existsSync(DATA_DIR)

  p.log.step("This will remove:")
  if (pid) p.log.info("Stop the running server")
  if (desktopPath) p.log.info(`Delete desktop app (${desktopPath})`)
  if (dataExists) p.log.info(`Delete all data (${DATA_DIR})`)
  p.log.info("Uninstall the npm package")

  const confirm1 = await p.confirm({ message: "Are you sure you want to uninstall Huxflux?" })
  if (p.isCancel(confirm1) || !confirm1) {
    p.cancel("Uninstall cancelled.")
    process.exit(0)
  }

  let keepData = false
  if (dataExists) {
    const keep = await p.confirm({ message: "Keep your data (database, workspaces, config)?" })
    if (!p.isCancel(keep)) keepData = !!keep
  }

  const confirm2 = await p.confirm({ message: keepData ? "Proceed with uninstall (keeping data)?" : "⚠ This will DELETE all your data. Proceed?" })
  if (p.isCancel(confirm2) || !confirm2) {
    p.cancel("Uninstall cancelled.")
    process.exit(0)
  }

  // Remove system service
  const s0 = p.spinner()
  s0.start("Removing system service...")
  try { removeSystemService() } catch { /* not installed */ }
  s0.stop("System service removed ✓")

  // Stop server
  if (pid) {
    const s = p.spinner()
    s.start("Stopping server...")
    try { process.kill(pid, "SIGTERM") } catch { /* already gone */ }
    await new Promise(r => setTimeout(r, 2000))
    try { fs.unlinkSync(path.join(DATA_DIR, "server.pid")) } catch { /* already removed */ }
    try { fs.unlinkSync(path.join(DATA_DIR, "server.port")) } catch { /* already removed */ }
    try { fs.unlinkSync(path.join(DATA_DIR, "connection.json")) } catch { /* already removed */ }
    s.stop("Server stopped ✓")
  }

  // Remove desktop app
  if (desktopPath) {
    const s = p.spinner()
    s.start("Removing desktop app...")
    spawnSync("rm", ["-rf", desktopPath], { stdio: "pipe" })
    s.stop("Desktop app removed ✓")
  }

  // Remove data
  if (dataExists && !keepData) {
    const s = p.spinner()
    s.start("Removing data...")
    // The service env file is user-owned and may hold secrets the user keeps
    // elsewhere too; leave it for them to delete.
    const envFile = getServiceEnvFilePath(DATA_DIR)
    const keepEnvFile = fs.existsSync(envFile)
    for (const entry of fs.readdirSync(DATA_DIR)) {
      const entryPath = path.join(DATA_DIR, entry)
      if (keepEnvFile && entryPath === envFile) continue
      fs.rmSync(entryPath, { recursive: true, force: true })
    }
    if (!keepEnvFile) fs.rmSync(DATA_DIR, { recursive: true, force: true })
    s.stop(keepEnvFile ? `Data removed ✓ (kept your env file: ${envFile})` : "Data removed ✓")
  }

  // Uninstall npm package
  p.log.step("To complete the uninstall, run:")
  p.log.message("\n    npm uninstall -g @minuthq/huxflux\n")
  p.outro("Huxflux has been uninstalled.")
}

// ── Config ──────────────────────────────────────────────────────────────────

function cmdConfig(key?: string, value?: string) {
  const settingsFile = path.join(DATA_DIR, "settings.json")
  let settings: Record<string, unknown> = {}
  try { settings = JSON.parse(fs.readFileSync(settingsFile, "utf8")) } catch { /* file missing or malformed */ }

  if (key === "auto-update") {
    if (value === undefined) {
      console.info(`auto-update server: ${settings.autoUpdateServer ? "on" : "off"}`)
      return
    }

    if (value === "on" || value === "true") {
      settings.autoUpdateServer = true
    } else if (value === "off" || value === "false") {
      settings.autoUpdateServer = false
    } else {
      console.error(`Invalid value: ${value}. Use 'on' or 'off'.`)
      process.exit(1)
    }

    ensureDataDir()
    fs.writeFileSync(settingsFile, JSON.stringify(settings, null, 2))
    console.info(`auto-update server: ${settings.autoUpdateServer ? "on" : "off"}`)
    return
  }

  if (key === "channel") {
    if (value === undefined) {
      console.info(`update channel: ${settings.updateChannel === "beta" ? "beta" : "stable"}`)
      return
    }

    if (value === "stable" || value === "beta") {
      settings.updateChannel = value
    } else {
      console.error(`Invalid value: ${value}. Use 'stable' or 'beta'.`)
      process.exit(1)
    }

    ensureDataDir()
    fs.writeFileSync(settingsFile, JSON.stringify(settings, null, 2))
    console.info(`update channel: ${value}`)
    return
  }

  if (key === "mcp-name") {
    const cfg = loadConfig()
    if (value === undefined) {
      console.info(`mcp server name: ${cfg.mcpServerName ?? "huxflux"}`)
      return
    }
    const name = value.trim()
    if (name && name !== "huxflux") cfg.mcpServerName = name
    else delete cfg.mcpServerName
    saveConfig(cfg)
    console.info(`mcp server name: ${cfg.mcpServerName ?? "huxflux"} (restart the server to apply)`)
    return
  }

  // No key or unknown key: show all config
  console.info(`
huxflux config — View and modify settings

Usage:
  huxflux config channel              Show update channel (stable or beta)
  huxflux config channel stable|beta  Switch update channel
  huxflux config auto-update          Show auto-update status
  huxflux config auto-update on|off   Enable/disable server auto-updates
  huxflux config mcp-name             Show the name the MCP server reports
  huxflux config mcp-name <name>      Set it (e.g. after renaming the app); "huxflux" resets
`)
}

// ── Proxy ──────────────────────────────────────────────────────────────────────

async function cmdProxy(sub?: string) {
  const cfg = loadConfig()

  // `huxflux proxy off` — stop tunneling through the proxy.
  if (sub === "off" || sub === "disable") {
    if (!cfg.proxyUrl) { console.info("Proxy is not configured."); return }
    delete cfg.proxyUrl
    saveConfig(cfg)
    console.info("Proxy disabled.")
    if (getRunningPid() !== null) console.info("Restart the server to apply: huxflux restart")
    return
  }

  if (sub && sub !== "set") {
    console.error(`Unknown proxy command: ${sub}. Use 'huxflux proxy [set|off]'.`)
    process.exit(1)
  }

  // `huxflux proxy [set]` — interactively configure the URL and sign in.
  const p = await import("@clack/prompts")
  console.info("")
  p.intro("Huxflux Proxy")
  if (cfg.proxyUrl) p.log.info(`Current proxy: ${cfg.proxyUrl}`)

  const ok = await runProxySetup(p)
  if (!ok) { p.cancel("Proxy setup cancelled."); process.exit(0) }

  if (getRunningPid() !== null) {
    p.log.warning("Restart the server to apply the change: huxflux restart")
  }
  p.outro("Proxy configured. Sign in with your account in the web app and pick this server by name.")
}

// ── Help ─────────────────────────────────────────────────────────────────────

function printHelp() {
  console.info(`
huxflux — Huxflux server

Usage:
  huxflux [start]   Start the server in the background (auto-restarts on crash)
  huxflux setup     Interactive setup wizard (install components, start server)
  huxflux open [host]   Open the web app and auto-connect to this server
  huxflux stop      Stop the running server
  huxflux restart   Restart the server (keeps auto-start enabled)
  huxflux status    Show server status, URL, and auth token
  huxflux agent list|get|create|status   Manage agents on the running server
                    (run 'huxflux agent' for details; e.g. create one in triage)
  huxflux logs      Tail the server log (Ctrl+C to exit)
  huxflux crashes   Tail the crash log
  huxflux run       Run in the foreground (process managers / debug)
  huxflux service [enable|disable|status]   Manage auto-start on login
  huxflux sandbox [add|remove|enable|disable|setup]   Manage sandboxing
  huxflux security  Show security recommendations
  huxflux token          Print the auth token
  huxflux token rotate   Rotate to a new auth token
  huxflux audit          Tail the request audit log
  huxflux restore        Restore DB from latest backup (server must be stopped)
  huxflux restore 2      Restore DB from older backup (.bak2)
  huxflux reset          ⚠️  Erase all data and start fresh (3 confirmations required)
  huxflux update         Update huxflux to the latest version
  huxflux config channel [stable|beta]  View or switch update channel
  huxflux config auto-update [on|off]   View or set server auto-update
  huxflux config mcp-name [name]        View or set the MCP server's reported name
  huxflux proxy [set]    Reach this server over the Internet through a proxy (sign in)
  huxflux proxy off      Stop tunneling through the proxy
  huxflux data copy dev-to-prod    Copy dev database to production
  huxflux data copy prod-to-dev    Copy production database to dev
  huxflux uninstall      Remove Huxflux (server, desktop, data)
  huxflux help           Show this message

Environment variables:
  HUXFLUX_DIR   Data directory (default: ~/huxflux). Set to a different path to
                run multiple independent instances on the same machine.
                All other paths (DB, workspaces, logs, config) are derived from this.
  PORT          Override the server port (default: 4321)
  PROXY_URL     Public proxy to tunnel through (e.g. wss://proxy.example.com).
                Prefer 'huxflux proxy' — it also runs the one-time sign-in.

Background service env file:
  <HUXFLUX_DIR>/env (default ~/huxflux/env) is sourced by the service launcher
  just before it starts the server, so its values override the defaults. Use
  shell syntax (KEY=value). Huxflux never writes or deletes it; keep it chmod 600.
`.trimStart())
}

// ── Dispatch ──────────────────────────────────────────────────────────────────

const [,, cmd = "start", ...cmdArgs] = process.argv

switch (cmd) {
  case "start":       cmdStart().catch(console.error); break
  case "_supervisor": runSupervisor(); break
  case "open":        cmdOpen(cmdArgs[0]); break
  case "stop":        cmdStop(); break
  case "restart":     cmdRestart().catch((err) => { console.error(err); process.exit(1) }); break
  case "_restart":    runRestart().catch((err) => { console.error(err); process.exit(1) }); break
  case "status":      cmdStatus().catch(console.error); break
  case "agent":       cmdAgent(cmdArgs).catch(console.error); break
  case "logs":        cmdLogs(); break
  case "crashes":     cmdCrashes(); break
  case "run":         cmdRun(); break
  case "token":    cmdToken(cmdArgs[0]); break
  case "audit":    cmdAudit(); break
  case "restore":  cmdRestore(cmdArgs[0]); break
  case "reset":    cmdReset().catch(console.error); break
  case "update":   cmdUpdate(); break
  case "setup":    cmdSetup().catch(console.error); break
  case "config":    cmdConfig(cmdArgs[0], cmdArgs[1]); break
  case "proxy":     cmdProxy(cmdArgs[0]).catch(console.error); break
  case "data":      cmdData(cmdArgs[0], cmdArgs[1]).catch(console.error); break
  case "uninstall": cmdUninstall().catch(console.error); break
  case "sandbox":  cmdSandbox(cmdArgs[0], ...cmdArgs.slice(1)); break
  case "service":  cmdService(cmdArgs[0]); break
  case "_postinstall": cmdPostinstall(); break
  case "security": printDisclaimer(); break
  case "--version":
  case "-v":       console.info(VERSION); break
  case "help":
  case "--help":
  case "-h":       printHelp(); break
  default:
    console.error(`Unknown command: ${cmd}`)
    printHelp()
    process.exit(1)
}
