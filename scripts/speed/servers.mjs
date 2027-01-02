// The two servers, behind the same few functions. Everything goes over their own HTTP API.

import { spawn } from "node:child_process"
import { closeSync, existsSync, mkdirSync, openSync, readFileSync, writeFileSync } from "node:fs"
import http from "node:http"
import { join } from "node:path"
import { DatabaseSync } from "node:sqlite"
import { childrenOf, commandOf, pause, until } from "./system.mjs"

const keep = new http.Agent({ keepAlive: true })

class Server {
  constructor(programs, home) {
    Object.assign(this, { programs, home, token: "" })
    mkdirSync(home, { recursive: true })
  }

  /** Starts it, and returns as soon as it answers, with how long that took in ms. */
  async start() {
    const started = performance.now()
    const log = openSync(join(this.home, "server.log"), "a")
    const { program, args, env } = this.command()
    const surroundings = { PATH: `${this.programs.folder}:/usr/bin:/bin`, HOME: this.home, TMPDIR: this.home, LANG: "C.UTF-8" }
    this.child = spawn(program, args, { cwd: this.home, env: { ...surroundings, ...env }, stdio: ["ignore", log, log] })
    closeSync(log)
    this.ended = new Promise((resolve) => this.child.on("exit", resolve).on("error", resolve))
    for (;;) {
      const answer = await this.request("GET", this.health, undefined, { agent: false }).catch(() => null)
      if (answer?.status === 200) break
      if (this.child.exitCode !== null || !this.child.pid) throw new Error(`${this.name} ended: ${readFileSync(join(this.home, "server.log"), "utf8").slice(-2000)}`)
      if (performance.now() - started > 60_000) throw new Error(`${this.name} did not answer`)
      await pause(1)
    }
    return performance.now() - started
  }

  async stop() {
    if (!this.child?.pid) return
    this.child.kill("SIGTERM")
    const late = pause(20_000).then(() => "late")
    if ((await Promise.race([this.ended, late])) === "late") {
      this.child.kill("SIGKILL")
      await this.ended
    }
  }

  request(method, path, content, more = {}) {
    return new Promise((resolve, reject) => {
      const body = content === undefined ? undefined : JSON.stringify(content)
      const headers = { authorization: `Bearer ${this.token}`, ...(body && { "content-type": "application/json", "content-length": Buffer.byteLength(body) }) }
      const request = http.request({ host: "127.0.0.1", port: this.port, method, path, headers, agent: keep, ...more }, (response) => {
        const parts = []
        response.on("data", (part) => parts.push(part))
        response.on("end", () => resolve({ status: response.statusCode, text: Buffer.concat(parts).toString() }))
        response.on("error", reject)
      })
      request.on("error", reject)
      request.end(body)
    })
  }

  async json(method, path, content) {
    const { status, text } = await this.request(method, path, content)
    if (status >= 300) throw new Error(`${this.name} ${method} ${path}: ${status} ${text.slice(0, 500)}`)
    return text ? JSON.parse(text) : null
  }

  /** Every text that it saved for these agents, read from its database when it has stopped. */
  saved(queries, file) {
    const database = new DatabaseSync(file, { readOnly: true })
    const texts = queries.flatMap((query) => database.prepare(query).all().map((row) => Object.values(row).join("\n")))
    database.close()
    return texts
  }
}

export class Today extends Server {
  name = "today"
  port = 4321
  health = "/health"

  constructor(programs, home) {
    super(programs, home)
    this.token = "speed"
    // It writes its port here, whatever HUXFLUX_DIR says.
    mkdirSync(this.data, { recursive: true })
  }

  get data() {
    return join(this.home, "huxflux")
  }

  command() {
    const claude = join(this.programs.folder, "claude")
    return {
      program: process.execPath,
      args: [this.programs.today],
      // As its own command starts it.
      env: { NODE_ENV: "production", UV_THREADPOOL_SIZE: "64", PORT: String(this.port), AUTH_TOKEN: this.token, HUXFLUX_DIR: this.data, CLAUDE_BIN: claude },
    }
  }

  processes() {
    return { server: this.child.pid }
  }

  /** It is as soon as it answers. */
  async usable() {
    await this.json("GET", "/api/agents")
  }

  async prepare() {}

  async repository(folder) {
    return (await this.json("POST", "/api/repos", { name: "app", path: folder, branchFrom: "main", remote: "origin" })).id
  }

  async agent(name, repository) {
    const { id } = await this.json("POST", "/api/agents", { title: name, branch: `speed/${name}`, repoId: repository })
    return id
  }

  async workspace(agent) {
    const { path } = await this.json("GET", `/api/agents/${agent}/worktree-path`)
    return { id: agent, folder: path }
  }

  say = (agent, content) => this.json("POST", `/api/agents/${agent}/messages`, { content })

  /** Each app connects once, and asks for the chats that it shows. */
  async follow({ agents = [], workspace }, onText) {
    const socket = new WebSocket(`ws://127.0.0.1:${this.port}/ws?token=${this.token}`)
    socket.addEventListener("message", (message) => onText(message.data))
    await new Promise((resolve, reject) => {
      socket.addEventListener("open", resolve)
      socket.addEventListener("error", reject)
    })
    for (const agentId of workspace ? [workspace.id] : agents) socket.send(JSON.stringify({ type: "subscribe", agentId }))
    return () => socket.close()
  }

  isAboutFiles = (text) => text.startsWith('{"type":"file:changed"')
  list = () => this.request("GET", "/api/agents")
  open = (chat) => this.request("GET", `/api/agents/${chat}`)
  folder = (workspace) => this.request("GET", `/api/agents/${workspace.id}/files/list?path=d01`)
  chats = async () => (await this.json("GET", "/api/agents")).map((chat) => chat.id)
  savedTexts = () => this.saved(["SELECT content FROM messages", "SELECT preceding_text, args, result FROM tool_calls"], join(this.data, "huxflux.db"))
}

export class New extends Server {
  name = "new"
  port = 4380
  health = "/v1/health"

  constructor(programs, home) {
    super(programs, home)
    const harness = { name: "speed", title: "Speed", program: join(programs.folder, "agent"), arguments: ["acp"], needs: {} }
    writeFileSync(join(home, "settings.json"), JSON.stringify({ harnesses: [harness] }))
  }

  command() {
    return { program: this.programs.new, args: [], env: { HUXFLUX_HOME: this.home, HUXFLUX_LISTEN: `127.0.0.1:${this.port}` } }
  }

  processes() {
    const parts = childrenOf(this.child.pid).map((pid) => [commandOf(pid)[1], pid])
    return { starter: this.child.pid, ...Object.fromEntries(parts) }
  }

  /** Once its runner is connected, so that agents can start. */
  async usable() {
    const file = join(this.home, "hub/local-token")
    await until("the token", () => existsSync(file))
    this.token = readFileSync(file, "utf8")
    this.machine = (await until("the runner", async () => (await this.data("/v1/machines")).find((machine) => machine.connected))).id
  }

  data = async (path) => (await this.json("GET", path)).data

  /** Agents without limits, as in the earlier server, and no questions to a model about names. */
  async prepare() {
    await this.json("POST", "/v1/access", { scope: "default", access: { isolation: "as_you" } })
    await this.json("POST", "/v1/naming", { by: "off" })
  }

  async repository(folder) {
    const { id } = await this.json("POST", "/v1/repositories", { name: "app" })
    await this.json("POST", `/v1/repositories/${id}/folder`, { machine: this.machine, folder })
    return id
  }

  async agent(name, repository) {
    const { id } = await this.json("POST", "/v1/agents", { name, harness: "speed", machine: this.machine, repository })
    return id
  }

  async workspace() {
    const ready = async () => (await this.data("/v1/workspaces")).find((workspace) => workspace.state === "ready")
    const { id, folder } = await until("the workspace", ready, 300)
    return { id, folder }
  }

  say = (agent, text) => this.json("POST", `/v1/agents/${agent}/messages`, { text })

  async follow({ workspace }, onText) {
    const query = workspace ? `topics=workspace:${workspace.id}&show=${workspace.id}` : "topics=agent"
    const headers = { authorization: `Bearer ${this.token}` }
    const request = http.get({ host: "127.0.0.1", port: this.port, path: `/v1/events?${query}`, headers, agent: false })
    const response = await new Promise((resolve, reject) => request.on("response", resolve).on("error", reject))
    if (response.statusCode !== 200) throw new Error(`events: ${response.statusCode}`)
    let rest = ""
    response.setEncoding("utf8")
    response.on("data", (part) => {
      const events = (rest + part).split("\n\n")
      rest = events.pop()
      for (const event of events) onText(event)
    })
    response.on("error", () => {})
    return () => request.destroy()
  }

  isAboutFiles = (text) => text.includes("event: workspace.changes")
  list = () => this.request("GET", "/v1/agents")
  open = (chat) => this.request("GET", `/v1/agents/${chat}/transcript?limit=75`)
  folder = (workspace) => this.request("GET", `/v1/workspaces/${workspace.id}/folder?path=d01`)
  chats = async () => (await this.data("/v1/agents")).map((chat) => chat.id)
  savedTexts = () => this.saved(["SELECT content FROM agents_entries", "SELECT text FROM agents_entry_text ORDER BY position"], join(this.home, "hub/hub.db"))
}
