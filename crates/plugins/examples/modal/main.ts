// Answers the hub. Node runs these files as they are.
import http from "node:http";
import { createInterface } from "node:readline";

import { ModalClient } from "modal";

import type { Order } from "./huxflux.ts";
import { Problem, explain } from "./problems.ts";
import { check, list, remove, start, stop, type Place } from "./sandboxes.ts";

type Params = Record<string, unknown>;

interface Message {
  id?: number;
  method: string;
  params?: Params;
}

// Modal's client finds the way through the proxy itself. With Node doing the same, it would ask the proxy for the proxy.
http.globalAgent = new http.Agent();

const say = (text: string) => void process.stderr.write(`${text}\n`);
// Tests put a service of their own there.
const server = process.argv[2] ?? "https://api.modal.com:443";
const { MODAL_TOKEN_ID: tokenId = "", MODAL_TOKEN_SECRET: tokenSecret = "" } = process.env;
let client: ModalClient | undefined;

function modal(): ModalClient {
  if (client) return client;
  // The client has an option for this, but ignores it. Without it, it also asks a host that isn't open to this plugin.
  process.env.MODAL_SERVER_URL = server;
  // The output belongs to the answers.
  const logger = { debug: () => undefined, info: () => undefined, warn: say, error: say };
  const made = new ModalClient({ tokenId, tokenSecret, logger });
  if (made.profile.serverUrl !== server) throw new Problem("Modal's client would ask another server.");
  return (client = made);
}

/** Both become part of a name, so nothing else may get in. */
function place({ mark, id }: Params, signal: AbortSignal): Place {
  if (!/^[0-9a-f]+$/.test(String(mark))) throw new Problem("The hub didn't say which one it is.");
  if (!/^[0-9a-z_-]+$/i.test(String(id))) throw new Problem("This needs the ID of a sandbox.");
  return { modal: modal(), key: tokenSecret, mark: String(mark), id: String(id), signal };
}

const orders: Record<string, (params: Params, signal: AbortSignal) => Promise<object>> = {
  "sandboxes/check": async () => check(modal()),
  "sandboxes/list": async (params, signal) => list(place({ ...params, id: "all" }, signal)),
  "sandboxes/start": async (params, signal) => inTurn(place(params, signal), (at) => start(at, params as unknown as Order)),
  "sandboxes/stop": async (params, signal) => inTurn(place(params, signal), stop),
  "sandboxes/remove": async (params, signal) => inTurn(place(params, signal), remove),
};

const turns = new Map<string, Promise<unknown>>();

/** Modal's client can't be interrupted, so what was cancelled may still go on when the next request arrives. */
async function inTurn(at: Place, work: (at: Place) => Promise<object>): Promise<object> {
  const mine = (turns.get(at.id) ?? Promise.resolve()).then(() => {
    at.signal.throwIfAborted();
    return work(at);
  });
  const over = mine.catch(() => undefined);
  turns.set(at.id, over);
  void over.then(() => turns.get(at.id) === over && turns.delete(at.id));
  return mine;
}

const running = new Map<number, AbortController>();

async function obey(id: number, method: string, params: Params): Promise<object> {
  const order = Object.hasOwn(orders, method) ? orders[method] : undefined;
  if (!order) return { error: { code: -32601, message: `There is no method ${method}.` } };
  const { signal } = running.set(id, new AbortController()).get(id) as AbortController;
  const cancelled = new Promise<never>((_, refuse) => {
    signal.addEventListener("abort", () => refuse(new Problem("It was cancelled.")));
  });
  try {
    return { result: await Promise.race([order(params, signal), cancelled]) };
  } catch (error) {
    const data = error instanceof Problem && error.kind ? { kind: error.kind } : undefined;
    return { error: { code: 1, message: explain(error), data } };
  } finally {
    running.delete(id);
  }
}

async function answer({ id, method, params = {} }: Message): Promise<void> {
  if (method === "cancel") running.get(Number(params.id))?.abort();
  if (id === undefined) return;
  const reply = method === "initialize" ? { result: { protocol: 1, id: params.id } } : await obey(id, method, params);
  process.stdout.write(`${JSON.stringify({ jsonrpc: "2.0", id, ...reply })}\n`);
}

const input = createInterface({ input: process.stdin });
input.on("line", (line) => void answer(JSON.parse(line) as Message));
// The connection to Modal would keep it alive.
input.on("close", () => process.exit(0));
