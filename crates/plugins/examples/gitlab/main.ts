// Answers the hub. Node runs these files as they are. Its proxy for `fetch` needs version 22.21.
import { createInterface } from "node:readline";

import { Asking, Problem } from "./api.ts";
import { findDetails } from "./details.ts";
import type { MergeOrder, NewPull } from "./huxflux.ts";
import { findMerging, findMergeState, merge } from "./merging.ts";
import { findChanges, findRepository, open } from "./pulls.ts";
import { askReviewers, deleteLine, setDraft } from "./review.ts";

type Params = Record<string, unknown>;

interface Message {
  id?: number;
  method: string;
  params?: Params;
}

const questions: Record<string, (asking: Asking, repository: string, params: Params) => Promise<unknown>> = {
  "code_host/repository": findRepository,
  "code_host/changes": (asking, repository, { cursor }) => findChanges(asking, repository, cursor as string | null),
  "code_host/details": (asking, repository, { numbers }) => findDetails(asking, repository, numbers as number[]),
  "code_host/open": (asking, repository, { pull }) => open(asking, repository, pull as NewPull),
  "code_host/set_draft": (asking, repository, { number, draft }) =>
    setDraft(asking, repository, Number(number), draft === true),
  "code_host/ask_reviewers": (asking, repository, { number, names }) =>
    askReviewers(asking, repository, Number(number), names as string[]),
  "code_host/merge_state": (asking, repository, { number }) => findMergeState(asking, repository, Number(number)),
  "code_host/merge": (asking, repository, { number, order }) =>
    merge(asking, repository, Number(number), order as MergeOrder),
  "code_host/merging": (asking, repository, { number }) => findMerging(asking, repository, Number(number)),
  "code_host/delete_line": (asking, repository, { line, commit }) =>
    deleteLine(asking, repository, String(line), String(commit)),
};

let address = "";
const running = new Map<number, AbortController>();

function begin(params: Params): object {
  address = (params.code_host as { address: string }).address;
  return { protocol: 1, id: "huxflux.gitlab" };
}

async function ask(id: number, method: string, params: Params): Promise<object> {
  const find = Object.hasOwn(questions, method) ? questions[method] : undefined;
  if (!find) return { error: { code: -32601, message: `There is no method ${method}.` } };
  const abort = new AbortController();
  running.set(id, abort);
  const asking = new Asking(address, process.env.GITLAB_TOKEN ?? "", abort.signal);
  try {
    return { result: { result: await find(asking, String(params.repository), params), used: asking.used } };
  } catch (error) {
    const known = error instanceof Problem ? error : new Problem("unavailable", `The plugin failed: ${String(error)}`);
    const data = { kind: known.kind, until_ms: known.untilMs, used: asking.used };
    return { error: { code: 1, message: known.message, data } };
  } finally {
    running.delete(id);
  }
}

async function answer({ id, method, params = {} }: Message): Promise<void> {
  if (method === "cancel") running.get(Number(params.id))?.abort();
  if (id === undefined) return;
  const reply = method === "initialize" ? { result: begin(params) } : await ask(id, method, params);
  process.stdout.write(`${JSON.stringify({ jsonrpc: "2.0", id, ...reply })}\n`);
}

// Node ends by itself when the hub closes the input.
createInterface({ input: process.stdin }).on("line", (line) => void answer(JSON.parse(line) as Message));
