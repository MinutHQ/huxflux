// The hub decides what should be there. This makes it so at Vercel, however far an earlier try came.
import { open, readFile, stat } from "node:fs/promises";
import { join } from "node:path";

import { Problem, type Request, type Vercel } from "./api.ts";
import { pack, type Packed } from "./archive.ts";
import type { Found, Order } from "./huxflux.ts";
import { policy } from "./policy.ts";

interface Sandbox {
  name: string;
  status: string;
  createdAt: number;
  statusUpdatedAt?: number;
  tags?: Record<string, string>;
}

interface Session {
  id: string;
  cwd: string;
  status: string;
  startedAt?: number;
  requestedAt: number;
  timeout: number;
}

interface Both {
  sandbox: Sandbox;
  session: Session;
}

interface Page {
  sandboxes: Sandbox[];
  pagination: { next: string | null };
}

const FOLDER = ".huxflux-run";
const PAGE_SIZE = "50";
const MOST_PAGES = 40;
/** The hub ends it before. This is for a hub that is away. */
const GRACE_MS = 5 * 60_000;
/** Starting takes a moment, so the ends never fit exactly. */
const LEAST_MS = 60_000;
/** As ELF files call it. */
const ARM64 = 183;
const LOOK_EVERY_MS = 1000;
const TO_SETTLE_MS = 120_000;
const TO_UPLOAD_MS = 180_000;
/** Each of these runs, or is about to. */
const RUNNING = ["pending", "running"];
/** Each of these ends by itself, and nothing can be done meanwhile. */
const ENDING = ["stopping", "snapshotting"];

const path = (name: string) => `/v2/sandboxes/${encodeURIComponent(name)}`;
const inSession = ({ id }: Session, what: string) => `/v2/sandboxes/sessions/${encodeURIComponent(id)}/${what}`;

/** Asks for little, only to see whether the token fits the project. */
export async function check(vercel: Vercel): Promise<object> {
  await vercel.json("/v2/sandboxes", { query: { project: vercel.project, limit: "1" } });
  return {};
}

export async function list(vercel: Vercel, prefix: string): Promise<{ sandboxes: Found[] }> {
  const found: Found[] = [];
  let cursor: string | undefined;
  for (let pages = 0; pages < MOST_PAGES; pages += 1) {
    const query = { project: vercel.project, namePrefix: prefix, sortBy: "name", limit: PAGE_SIZE, cursor };
    const { sandboxes, pagination } = await vercel.json<Page>("/v2/sandboxes", { query });
    for (const { name, status, statusUpdatedAt, createdAt } of sandboxes) {
      // In case the service ignores a filter that it doesn't know.
      if (!name.startsWith(prefix)) continue;
      const isRunning = RUNNING.includes(status);
      found.push({
        id: name.slice(prefix.length),
        is_running: isRunning,
        since_ms: isRunning ? (statusUpdatedAt ?? createdAt) : null,
      });
    }
    if (!pagination.next) return { sandboxes: found };
    cursor = pagination.next;
  }
  // Half a list would look as if the rest was gone.
  throw new Problem("There are too many sandboxes in this project.");
}

export async function stop(vercel: Vercel, name: string): Promise<object> {
  const both = await find(vercel, name);
  if (both && RUNNING.includes(both.sandbox.status)) await end(vercel, both.session);
  return {};
}

export async function remove(vercel: Vercel, name: string): Promise<object> {
  const query = { projectId: vercel.project, deleteOrphanSnapshots: "true" };
  // Vercel ends it first, which can take a while.
  await unlessGone(vercel.text(path(name), { method: "DELETE", query, patienceMs: 40_000 }));
  return {};
}

export async function start(vercel: Vercel, name: string, order: Order): Promise<object> {
  const networkPolicy = policy(order);
  // Tells whether they changed, without anything about a credential.
  const limits = vercel.mark(JSON.stringify(networkPolicy));
  const timeout = Math.max(order.ends_at_ms - Date.now(), 0) + GRACE_MS;
  const wanted = { networkPolicy, timeout, tags: { made_by: "huxflux", limits } };
  let both = (await settled(vercel, name)) ?? (await create(vercel, name, order, wanted));
  const query = { projectId: vercel.project };
  if (!RUNNING.includes(both.sandbox.status)) {
    await vercel.text(path(name), { method: "PATCH", query, json: wanted });
    both = await vercel.json<Both>(path(name), { query: { ...query, resume: "true" } });
  } else {
    if (both.sandbox.tags?.limits !== limits) {
      await limit(vercel, both.session, networkPolicy);
      const tags = { ...both.sandbox.tags, limits };
      await vercel.text(path(name), { method: "PATCH", query, json: { networkPolicy, tags } });
      both.sandbox.tags = tags;
    }
    await extend(vercel, both.session, order);
  }
  const { sandbox, session } = both;
  // Nothing runs any more after it was stopped, and an earlier try may have ended before this.
  if (order.code !== null || sandbox.tags?.runs !== session.id) await run(vercel, name, both, order);
  return {};
}

async function find(vercel: Vercel, name: string): Promise<Both | undefined> {
  const query = { projectId: vercel.project, resume: "false" };
  return unlessGone(vercel.json<Both>(path(name), { query }));
}

async function unlessGone<T>(asked: Promise<T>): Promise<T | undefined> {
  try {
    return await asked;
  } catch (error) {
    if (error instanceof Problem && error.status === 404) return undefined;
    throw error;
  }
}

async function end(vercel: Vercel, session: Session): Promise<void> {
  try {
    await vercel.text(inSession(session, "stop"), { method: "POST" });
  } catch (error) {
    const isOver = error instanceof Problem && [404, 410, 422].includes(error.status);
    if (!isOver) throw error;
  }
}

/** As it is once it isn't ending any more. */
async function settled(vercel: Vercel, name: string): Promise<Both | undefined> {
  const until = Date.now() + TO_SETTLE_MS;
  for (;;) {
    const both = await find(vercel, name);
    if (!both || !ENDING.includes(both.sandbox.status)) return both;
    if (Date.now() > until) throw new Problem("Vercel still ends the sandbox. It is started once that is done.");
    await vercel.wait(LOOK_EVERY_MS);
  }
}

async function create(vercel: Vercel, name: string, order: Order, wanted: object): Promise<Both> {
  const json = {
    projectId: vercel.project,
    name,
    image: order.image || undefined,
    architecture: await architecture(order),
    persistent: true,
    // Else Vercel deletes the files of a stopped one after a while.
    snapshotExpiration: 0,
    // Only the last one is ever used, and each costs money.
    keepLastSnapshots: { count: 1, deleteEvicted: true },
    ...wanted,
  };
  try {
    return await vercel.json<Both>("/v3/sandboxes", { method: "POST", json, once: true, patienceMs: 90_000 });
  } catch (error) {
    // The answer may have been lost, or another try was faster. A name is there only once in a project.
    const made = await find(vercel, name).catch(() => undefined);
    if (made) return made;
    throw error;
  }
}

/** The machine has to fit the programs. Their header says what they are for. */
async function architecture(order: Order): Promise<"arm64" | "amd64"> {
  const file = await open(join(order.programs, "huxflux"));
  try {
    const { buffer } = await file.read(Buffer.alloc(20), 0, 20, 0);
    return buffer.readUInt16LE(18) === ARM64 ? "arm64" : "amd64";
  } finally {
    await file.close();
  }
}

/** Rather nothing runs than something with limits that the user has taken back. */
async function limit(vercel: Vercel, session: Session, networkPolicy: object): Promise<void> {
  try {
    await vercel.text(inSession(session, "network-policy"), { method: "POST", json: networkPolicy });
  } catch (error) {
    await end(vercel, session).catch(() => undefined);
    throw error;
  }
}

/** The end of a session can only be moved away. The hub stops it if it has to end sooner. */
async function extend(vercel: Vercel, session: Session, order: Order): Promise<void> {
  const ends = (session.startedAt ?? session.requestedAt) + session.timeout;
  const duration = order.ends_at_ms + GRACE_MS - ends;
  if (duration < LEAST_MS) return;
  await vercel.text(inSession(session, "extend-timeout"), { method: "POST", json: { duration }, once: true });
}

async function run(vercel: Vercel, name: string, { sandbox, session }: Both, order: Order): Promise<void> {
  const folder = join(session.cwd, FOLDER);
  const programs = [join(order.programs, "huxflux"), join(order.programs, "hux")];
  const sizes = await Promise.all(programs.map(async (file) => (await stat(file)).size));
  const version = [order.version, ...sizes].join("-");
  const files: Packed[] = [{ name: "run.sh", content: Buffer.from(order.script), mode: 0o700 }];
  if (order.code !== null) files.push({ name: "code", content: Buffer.from(order.code), mode: 0o600 });
  if (!(await has(vercel, session, folder, version))) {
    const [huxflux, hux] = await Promise.all(programs.map((file) => readFile(file)));
    if (huxflux && hux) {
      files.push({ name: "huxflux", content: huxflux, mode: 0o755 }, { name: "hux", content: hux, mode: 0o755 });
    }
    // Last, so that it is there only if everything before is.
    files.push({ name: "version", content: Buffer.from(version), mode: 0o600 });
  }
  // Written next to the old ones first, because a program that runs can't be written to.
  const content = await pack(files.map((file) => ({ ...file, name: `new/${file.name}` })));
  const upload: Request = { method: "POST", archive: { content, folder }, patienceMs: TO_UPLOAD_MS };
  await vercel.text(inSession(session, "fs/write"), upload);
  const place = 'cd "$0" && mv -f new/* . && exec sh run.sh > log 2>&1';
  const json = { command: "sh", args: ["-c", place, folder], env: order.environment, cwd: session.cwd, sudo: false };
  await vercel.text(inSession(session, "cmd"), { method: "POST", json: { ...json, wait: false }, once: true });
  const tags = { ...sandbox.tags, runs: session.id };
  await vercel.text(path(name), { method: "PATCH", query: { projectId: vercel.project }, json: { tags } });
}

/** Whether the programs from an earlier start are still there. Also makes the folder. */
async function has(vercel: Vercel, session: Session, folder: string, version: string): Promise<boolean> {
  const script = 'mkdir -p "$0" && chmod 700 "$0" && [ "$(cat "$0/version" 2>/dev/null)" = "$1" ]';
  const json = { command: "sh", args: ["-c", script, folder, version], env: {}, cwd: session.cwd, sudo: false };
  const text = await vercel.text(inSession(session, "cmd"), { method: "POST", json: { ...json, wait: true } });
  // The first line says that it runs, and the last one how it ended.
  const lines = text.trim().split("\n");
  const last = JSON.parse(lines.at(-1) ?? "{}") as { command?: { exitCode?: number | null } };
  return last.command?.exitCode === 0;
}
