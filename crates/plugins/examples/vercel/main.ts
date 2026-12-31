// Answers the hub. Node runs these files as they are. Its proxy for `fetch` needs version 22.21.
import { createInterface } from "node:readline";

import { Problem, Vercel } from "./api.ts";
import { check, list, remove, start, stop } from "./sandboxes.ts";
import type { Order } from "./huxflux.ts";

type Params = Record<string, unknown>;

interface Message {
  id?: number;
  method: string;
  params?: Params;
}

/** Both become part of a name and of an address, so nothing else may get in. */
function named({ mark, id }: Params): string {
  if (!/^[0-9a-f]+$/.test(String(mark))) throw new Problem("The hub didn't say which one it is.");
  if (!/^[0-9a-z_-]+$/i.test(String(id))) throw new Problem("This needs the ID of a sandbox.");
  return `${prefix(String(mark))}${String(id)}`;
}

/** Several hubs can use one project. Each sees only its own. */
function prefix(mark: string): string {
  return `huxflux-${mark}-`;
}

const orders: Record<string, (vercel: Vercel, params: Params) => Promise<object>> = {
  "sandboxes/check": (vercel) => check(vercel),
  "sandboxes/list": (vercel, { mark }) => list(vercel, prefix(String(mark))),
  "sandboxes/start": (vercel, params) => start(vercel, named(params), params as unknown as Order),
  "sandboxes/stop": (vercel, params) => stop(vercel, named(params)),
  "sandboxes/remove": (vercel, params) => remove(vercel, named(params)),
};

const running = new Map<number, AbortController>();

async function obey(id: number, method: string, params: Params): Promise<object> {
  const order = Object.hasOwn(orders, method) ? orders[method] : undefined;
  if (!order) return { error: { code: -32601, message: `There is no method ${method}.` } };
  const abort = new AbortController();
  running.set(id, abort);
  try {
    const { VERCEL_TOKEN = "", VERCEL_TEAM_ID = "", VERCEL_PROJECT_ID = "" } = process.env;
    // Tests put a service of their own there.
    const address = process.argv[2] ?? "https://api.vercel.com";
    const vercel = new Vercel(address, VERCEL_TOKEN, VERCEL_TEAM_ID, VERCEL_PROJECT_ID, abort.signal);
    return { result: await order(vercel, params) };
  } catch (error) {
    const message = error instanceof Problem ? error.message : `The plugin failed: ${String(error)}`;
    return { error: { code: 1, message } };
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

// Node ends by itself when the hub closes the input.
createInterface({ input: process.stdin }).on("line", (line) => void answer(JSON.parse(line) as Message));
