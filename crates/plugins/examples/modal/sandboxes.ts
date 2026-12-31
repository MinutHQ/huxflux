// The hub decides what should be there. This makes it so at Modal, however far an earlier try came.
import { createHmac } from "node:crypto";
import { setTimeout as delay } from "node:timers/promises";

import { AlreadyExistsError, NotFoundError, type App, type Image, type ModalClient, type Sandbox } from "modal";

import { BOOT, NO_PROGRAMS, OTHER_PROGRAMS } from "./boot.ts";
import { files, forget, isLost, keep, newest } from "./files.ts";
import type { Found, Order } from "./huxflux.ts";
import { policy } from "./policy.ts";
import { Problem } from "./problems.ts";

/** Which sandbox a request is about. */
export interface Place {
  modal: ModalClient;
  /** Only its owner can find out what something was marked with. */
  key: string;
  mark: string;
  id: string;
  signal: AbortSignal;
}

const APP = "huxflux";
/** The hub ends it before. This is for a hub that is away. */
const GRACE_MS = 5 * 60_000;
const LONGEST_MS = 24 * 3_600_000;
const LOOK_EVERY_MS = 250;
const TO_END_MS = 40_000;
/** The hub waits for a minute, and then asks again. */
const TO_STOP_MS = 50_000;
/** Before a start, which may take longer. */
const TO_KEEP_MS = 80_000;
const TO_BEGIN_MS = 120_000;
/** One whose image doesn't fit ends within this time. */
const TO_SETTLE_MS = 2000;
/** An image that was made for the hub, and not one from a registry. */
const OWN_IMAGE = "modal:";

const name = ({ mark, id }: Place) => `huxflux-${mark}-${id}`;
const marked = ({ key }: Place, text: string) => createHmac("sha256", key).update(text).digest("hex").slice(0, 32);
const app = (modal: ModalClient): Promise<App> => modal.apps.fromName(APP, { createIfMissing: true });

export async function check(modal: ModalClient): Promise<object> {
  await app(modal);
  return {};
}

export async function list({ modal, mark }: Place): Promise<{ sandboxes: Found[] }> {
  const sandboxes: Found[] = [];
  const { appId } = await app(modal);
  for await (const sandbox of modal.sandboxes.list({ appId, tags: { mark } })) {
    const tags = await sandbox.getTags();
    // In case the service ignores a filter that it doesn't know.
    if (tags.mark !== mark || !tags.id) continue;
    sandboxes.push({ id: tags.id, is_running: true, since_ms: Number(tags.since) || null });
  }
  return { sandboxes };
}

export async function stop(at: Place): Promise<object> {
  const until = Date.now() + TO_STOP_MS;
  const ended = await stopped(at);
  if (ended && !(await isBroken(ended))) await keep(filesOf(at), ended, until - Date.now());
  return {};
}

export async function remove(at: Place): Promise<object> {
  const until = Date.now() + TO_STOP_MS;
  const ended = await stopped(at);
  await forget(filesOf(at), ended, until - Date.now());
  return {};
}

export async function start(at: Place, order: Order): Promise<object> {
  const outboundPolicy = await policy(at.modal, order);
  // Tells whether they changed, without anything about a credential.
  const limits = marked(at, JSON.stringify([order.network, order.credentials]));
  const sandbox = await find(at);
  if (sandbox && order.code === null) {
    const tags = await sandbox.getTags();
    if (tags.limits !== limits) {
      try {
        await sandbox.setOutboundPolicy(outboundPolicy);
      } catch (error) {
        // Rather nothing runs than something with limits that the user has taken back.
        await end(at, sandbox);
        throw error;
      }
      await sandbox.setTags({ ...tags, limits });
    }
    if (order.ends_at_ms > Number(tags.ends)) {
      throw new Problem("Modal can't give a sandbox more time once it runs. Stop it, and start it again.");
    }
    return {};
  }
  if (order.code === null) throw new Problem("The sandbox has ended. It is made again.");
  // One can still run: its runner never came, or it belongs to an earlier start.
  const ended = await stopped(at);
  let lost: unknown;
  if (ended && !(await isBroken(ended))) {
    await keep(filesOf(at), ended, TO_KEEP_MS).catch((error: unknown) => {
      if (!isLost(error)) throw error;
      lost = error;
    });
  }
  const kept = await newest(filesOf(at));
  const attempt = marked(at, order.code);
  const tags = { mark: at.mark, id: at.id, limits, attempt, ends: `${order.ends_at_ms}`, since: `${Date.now()}` };
  const image = kept ?? (await pick(at.modal, order.image));
  // What was kept has the programs of its first start. Those of an older hub still work, or else this one refuses them.
  const version = kept ? "" : order.version;
  await settled(at, await create(at, { ...order, version }, image, { outboundPolicy, tags }));
  if (lost) throw lost;
  return {};
}

const filesOf = (at: Place) => files(at.modal, at.id);

/** The last one that ran, once it doesn't any more. */
async function stopped(at: Place): Promise<Sandbox | undefined> {
  const sandbox = await find(at);
  if (sandbox) await end(at, sandbox);
  return sandbox ?? (await find(at, true));
}

/** It ended because of its image. With its files, no other would ever start. */
async function isBroken(ended: Sandbox): Promise<boolean> {
  const { exitCode } = await ended.status();
  return exitCode === NO_PROGRAMS || exitCode === OTHER_PROGRAMS;
}

async function find({ modal, ...at }: Place, includeTerminated = false): Promise<Sandbox | undefined> {
  try {
    return await modal.sandboxes.fromName(APP, name({ modal, ...at }), { includeTerminated });
  } catch (error) {
    if (error instanceof NotFoundError) return undefined;
    throw error;
  }
}

/** Returns once it is gone, because its name is free only then. */
async function end(at: Place, sandbox: Sandbox): Promise<void> {
  const until = Date.now() + TO_END_MS;
  await sandbox.terminate();
  while ((await sandbox.poll()) === null) {
    if (Date.now() > until) throw new Problem("Modal still ends the sandbox.");
    await delay(LOOK_EVERY_MS, undefined, { signal: at.signal });
  }
}

async function pick(modal: ModalClient, image: string): Promise<Image> {
  if (!image) throw new Problem("Choose an image that has the programs huxflux and hux. This plugin's README says how.");
  if (image.startsWith(OWN_IMAGE)) return modal.images.fromName(image.slice(OWN_IMAGE.length));
  return modal.images.fromRegistry(image);
}

async function create(
  at: Place,
  order: Order,
  image: Image,
  made: { outboundPolicy: Awaited<ReturnType<typeof policy>>; tags: Record<string, string> },
): Promise<Sandbox> {
  const left = Math.max(order.ends_at_ms - Date.now(), 0) + GRACE_MS;
  const home = await app(at.modal);
  await image.build(home);
  at.signal.throwIfAborted();
  try {
    return await at.modal.sandboxes.create(home, image, {
      name: name(at),
      timeoutMs: Math.min(Math.ceil(left / 1000) * 1000, LONGEST_MS),
      command: ["sh", "-c", BOOT],
      experimentalOptions: { enable_exit_snapshot: true },
      env: {
        ...order.environment,
        HUXFLUX_VERSION: order.version,
        HUXFLUX_SCRIPT: order.script,
        HUXFLUX_CODE: order.code ?? "",
      },
      ...made,
    });
  } catch (error) {
    // The client asks again if an answer was lost, and then finds what it made the first time.
    if (!(error instanceof AlreadyExistsError)) throw error;
    const sandbox = await find(at);
    if (sandbox && (await sandbox.getTags()).attempt === made.tags.attempt) return sandbox;
    throw error;
  }
}

/** Waits until it is clear that the image fits. Nothing else can tell the user why no runner comes. */
async function settled(at: Place, sandbox: Sandbox): Promise<void> {
  const until = Date.now() + TO_BEGIN_MS;
  let began: number | undefined;
  for (;;) {
    const { state, exitCode, message } = await sandbox.status();
    if (state === "terminated" || state === "terminating") throw new Problem(why(exitCode, message));
    if (state === "ready") began ??= Date.now();
    if (began !== undefined && Date.now() - began >= TO_SETTLE_MS) return;
    // It may still wait for a free machine. If no runner comes, the hub asks again.
    if (Date.now() > until) return;
    await delay(LOOK_EVERY_MS, undefined, { signal: at.signal });
  }
}

function why(exitCode: number | undefined, message: string | undefined): string {
  if (exitCode === NO_PROGRAMS) {
    return "This image doesn't have the programs huxflux and hux. This plugin's README says how to add them.";
  }
  if (exitCode === OTHER_PROGRAMS) {
    return "This image has another version of huxflux than this hub. Build it again under a new tag, and choose that.";
  }
  return `The sandbox ended at once${message ? `: ${message}` : "."}`;
}
