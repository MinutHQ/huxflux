// Made-up data that both servers get: chats written into the earlier server's database and then
// imported into the new one, and a large repository that each has a worktree of.

import { execFileSync } from "node:child_process"
import { mkdirSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { DatabaseSync } from "node:sqlite"

export const CHATS = 300
export const MESSAGES = 500

const WORDS = "the file agent change server test path build fails because value returns state message queue when user opens chat again after restart so we read it once and keep order".split(" ")

/** The same words every time. */
function writer() {
  let seed = 7
  const next = () => (seed = (seed * 48271) % 2147483647)
  return (least, most) => {
    const count = least + (next() % (most - least))
    return Array.from({ length: count }, () => WORDS[next() % WORDS.length]).join(" ")
  }
}

/** Half of the messages are the user's. Every answer has a tool call with some output. */
export function fillDatabase(file, repository) {
  const database = new DatabaseSync(file)
  database.exec("PRAGMA synchronous = OFF; BEGIN")
  const words = writer()
  const agent = database.prepare("INSERT INTO agents (id, repo_id, title, status, branch, location, provider, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, 'claude', ?, ?)")
  const message = database.prepare("INSERT INTO messages (id, agent_id, role, content, timestamp, created_at) VALUES (?, ?, ?, ?, '10:00', ?)")
  const call = database.prepare("INSERT INTO tool_calls (id, message_id, tool, args, result, order_idx) VALUES (?, ?, 'Bash', ?, ?, 0)")
  const start = Date.parse("2026-01-01T00:00:00Z")
  for (let chat = 0; chat < CHATS; chat++) {
    const id = `chat-${chat}`
    const at = (minute) => new Date(start + (chat * 1000 + minute) * 60_000).toISOString()
    agent.run(id, repository, words(3, 7), chat % 3 ? "done" : "in-review", `speed/${id}`, id, at(0), at(MESSAGES))
    for (let number = 0; number < MESSAGES; number++) {
      const isAnswer = number % 2 === 1
      message.run(`${id}-${number}`, id, isAnswer ? "assistant" : "user", isAnswer ? words(60, 200) : words(5, 50), at(number))
      if (isAnswer) call.run(`${id}-${number}-call`, `${id}-${number}`, JSON.stringify({ command: words(3, 10) }), words(20, 250))
    }
  }
  database.exec("COMMIT")
  database.close()
}

function git(folder, ...args) {
  // Not the user's own settings, such as signing.
  const env = { ...process.env, GIT_CONFIG_GLOBAL: "/dev/null", GIT_CONFIG_SYSTEM: "/dev/null" }
  execFileSync("git", ["-c", "user.name=Speed", "-c", "user.email=speed@example.com", "-c", "gc.auto=0", "-C", folder, ...args], { stdio: ["ignore", "ignore", "inherit"], env })
}

/** With this many folders at the top, each with 50 folders of 20 files: 100 make 100,000 files. */
export function makeRepository(folder, top) {
  mkdirSync(folder, { recursive: true })
  const words = writer()
  const name = (letter, number) => letter + String(number).padStart(2, "0")
  for (let first = 0; first < top; first++) {
    for (let second = 0; second < 50; second++) {
      const place = join(folder, name("d", first), name("e", second))
      mkdirSync(place, { recursive: true })
      for (let file = 0; file < 20; file++) writeFileSync(join(place, `${name("f", file)}.txt`), `${words(8, 16)}\n${words(8, 16)}\n`)
    }
  }
  git(folder, "init", "--quiet", "--initial-branch", "main")
  git(folder, "add", ".")
  git(folder, "commit", "--quiet", "--message", "first")
}
