// Measures today's server and the new one with the same script. See README.md.

import { execFileSync } from "node:child_process"
import { appendFileSync, existsSync, mkdirSync, readFileSync, rmSync } from "node:fs"
import { cpus, loadavg } from "node:os"
import { dirname, join } from "node:path"
import { parseArgs } from "node:util"
import { CHATS, fillDatabase, makeRepository } from "./data.mjs"
import { New, Today } from "./servers.mjs"
import { turnOnLoopback, until } from "./system.mjs"
import { table } from "./table.mjs"
import { largeRepository, starts, streaming, withData } from "./tests.mjs"

const [today, next, work, command, ...rest] = process.argv.slice(2)
const { values: options } = parseArgs({
  args: rest,
  options: {
    rounds: { type: "string", default: "5" },
    tests: { type: "string", default: "10,50,200,large,start,data,burst" },
    seconds: { type: "string", default: "8" },
    before: { type: "string" },
    results: { type: "string", default: join(work, "results.jsonl") },
  },
})
const programs = { folder: join(work, "programs"), today, new: next }
// Another build of the new server takes turns with it, to see what a change does.
const servers = options.before ? ["before", "new"] : ["today", "new"]
const programsOf = (name) => (name === "before" ? { ...programs, new: options.before } : programs)
const home = (name, use) => join(work, use, name)
const kinds = { today: Today, new: New, before: New }

const TESTS = {
  start: (kind, name) => starts(fresh(kind, name), () => new kind(programsOf(name), home(name, "run"))),
  data: (kind, name) => withData(new kind(programsOf(name), prepared(name, "data"))),
  10: (kind, name) => streaming(fresh(kind, name), { agents: 10, rate: 20, seconds: Number(options.seconds) }),
  50: (kind, name) => streaming(fresh(kind, name), { agents: 50, rate: 20, seconds: Number(options.seconds) }),
  200: (kind, name) => streaming(fresh(kind, name), { agents: 200, rate: 20, seconds: Number(options.seconds) }),
  "200x5": (kind, name) => streaming(fresh(kind, name), { agents: 200, rate: 5, seconds: Number(options.seconds) }),
  burst: (kind, name) => streaming(fresh(kind, name), { agents: 10, isBurst: true, rate: 1000, seconds: 0 }),
  large: (kind, name) => largeRepository(new kind(programsOf(name), prepared(name, "large"))),
}

/** Both builds of the new server use the same data, one after the other. */
const prepared = (name, use) => home(name === "before" ? "new" : name, use)

/** With an empty home. */
function fresh(kind, name) {
  rmSync(home(name, "run"), { recursive: true, force: true })
  return new kind(programsOf(name), home(name, "run"))
}

async function using(server, work) {
  await server.start()
  try {
    await server.usable()
    await server.prepare()
    return await work(server)
  } finally {
    await server.stop()
  }
}

async function prepare() {
  for (const use of ["data", "large", "small", "repository"]) rmSync(join(work, use), { recursive: true, force: true })
  makeRepository(join(work, "small"), 1)
  makeRepository(join(work, "repository"), 100)

  const earlier = new Today(programs, home("today", "data"))
  const repository = await using(earlier, () => earlier.repository(join(work, "small")))
  fillDatabase(join(earlier.data, "huxflux.db"), repository)
  const later = new New(programs, home("new", "data"))
  await using(later, async () => {
    const { program, env } = later.command()
    execFileSync(program, ["import", "--from", earlier.data, "--yes"], { env: { ...process.env, ...env }, stdio: "inherit" })
    await until("the import", async () => (await later.chats()).length === CHATS)
  })

  for (const name of ["today", "new"]) {
    const kind = kinds[name]
    const server = new kind(programs, home(name, "large"))
    await using(server, async () => {
      const agent = await server.agent("large", await server.repository(join(work, "repository")))
      const { folder } = await server.workspace(agent)
      console.info(`${name}: ${folder}`)
      if (!existsSync(join(folder, "d99/e49/f19.txt"))) throw new Error("the worktree is not complete")
    })
  }
}

function save(result) {
  mkdirSync(dirname(options.results), { recursive: true })
  appendFileSync(options.results, `${JSON.stringify(result)}\n`)
  console.info(JSON.stringify(result))
}

/** The servers take turns, and who begins changes every round. A failure is a result too. */
async function run() {
  for (let round = 1; round <= Number(options.rounds); round++) {
    for (const test of options.tests.split(",")) {
      const order = round % 2 ? servers : servers.toReversed()
      for (const server of order) {
        const about = { round, test, server, at: new Date().toISOString(), load: loadavg()[0], processors: cpus().length }
        const started = performance.now()
        const outcome = await TESTS[test](kinds[server], server).then((values) => ({ values }), (error) => ({ error: String(error.stack ?? error) }))
        save({ ...about, took: (performance.now() - started) / 1000, ...outcome })
      }
    }
  }
}

if (command === "table") {
  console.info(table(readFileSync(options.results, "utf8").trim().split("\n").map((line) => JSON.parse(line))))
} else {
  turnOnLoopback()
  if (command === "prepare") await prepare()
  else if (command === "run") await run()
  else throw new Error(`there is no command ${command}`)
}
process.exit(0)
