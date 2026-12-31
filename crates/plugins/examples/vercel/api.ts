// Sends requests to Vercel, and repeats those that can be repeated.
import { createHmac } from "node:crypto";
import { setTimeout as delay } from "node:timers/promises";

/** The message is for the user. */
export class Problem extends Error {
  status: number;
  code: string;

  constructor(message: string, status = 0, code = "") {
    super(message);
    this.status = status;
    this.code = code;
  }
}

export interface Request {
  method?: "GET" | "POST" | "PATCH" | "DELETE";
  query?: Record<string, string | undefined>;
  json?: object;
  /** A `.tar.gz`, and where to unpack it. */
  archive?: { content: Buffer; folder: string };
  /** What could be done twice isn't sent again if its answer was lost. */
  once?: boolean;
  patienceMs?: number;
}

const PATIENCE_MS = 20_000;
const WAITS_MS = [400, 800, 1600];
/** Anything longer is the hub's matter, which tries again later. */
const LONGEST_WAIT_MS = 10_000;

export class Vercel {
  readonly project: string;
  readonly signal: AbortSignal;
  #address: string;
  #token: string;
  #team: string;

  constructor(address: string, token: string, team: string, project: string, signal: AbortSignal) {
    this.#address = address;
    this.#token = token;
    this.#team = team;
    this.project = project;
    this.signal = signal;
  }

  /** Without the token, nobody can find out what this was made from. */
  mark(text: string): string {
    return createHmac("sha256", this.#token).update(text).digest("hex").slice(0, 32);
  }

  async wait(ms: number): Promise<void> {
    await delay(ms, undefined, { signal: this.signal });
  }

  /** The answer as text, because one of them is several lines of JSON. */
  async text(path: string, request: Request = {}): Promise<string> {
    for (let tries = 0; ; tries += 1) {
      const wait = WAITS_MS[tries];
      try {
        return await this.#exchange(path, request);
      } catch (error) {
        const known = error instanceof Refused || error instanceof Unanswered;
        if (!known || wait === undefined || this.signal.aborted) throw error;
        const isSafe = !request.once || (error instanceof Refused && error.status === 429);
        const asked = error instanceof Refused ? error.waitMs : 0;
        const isPassing = error instanceof Unanswered || error.status === 429 || error.status >= 500;
        if (!isSafe || !isPassing || asked > LONGEST_WAIT_MS) throw error;
        await this.wait(Math.max(wait, asked));
      }
    }
  }

  async json<T>(path: string, request: Request = {}): Promise<T> {
    const text = await this.text(path, request);
    try {
      return JSON.parse(text) as T;
    } catch {
      throw new Problem("Vercel's answer can't be read.");
    }
  }

  async #exchange(path: string, request: Request): Promise<string> {
    const { method = "GET", query = {}, json, archive, patienceMs = PATIENCE_MS } = request;
    const url = new URL(path, this.#address);
    for (const [name, value] of Object.entries({ teamId: this.#team, ...query })) {
      if (value !== undefined) url.searchParams.set(name, value);
    }
    const headers: Record<string, string> = { authorization: `Bearer ${this.#token}` };
    if (json) headers["content-type"] = "application/json";
    if (archive) Object.assign(headers, { "content-type": "application/gzip", "x-cwd": archive.folder });
    let response: Response;
    let text: string;
    try {
      const signal = AbortSignal.any([this.signal, AbortSignal.timeout(patienceMs)]);
      const body = json ? JSON.stringify(json) : archive && new Uint8Array(archive.content);
      // `fetch` would send the token to wherever it is sent.
      response = await fetch(url, { method, headers, body, redirect: "error", signal });
      text = await response.text();
    } catch (error) {
      const cause = error instanceof Error && error.cause instanceof Error ? error.cause : error;
      throw new Unanswered(`Vercel can't be reached: ${String(cause)}`);
    }
    if (!response.ok) throw refused(response, text);
    return text;
  }
}

class Unanswered extends Problem {}

class Refused extends Problem {
  waitMs = 0;
}

function refused(response: Response, text: string): Refused {
  let said: { code?: string; message?: string } | undefined;
  try {
    said = (JSON.parse(text) as { error?: typeof said }).error;
  } catch {
    said = undefined;
  }
  const words = `Vercel says: ${said?.message ?? `status ${response.status}`}`;
  const help: Record<number, string> = {
    401: "The token is missing or wrong, or has ended.",
    402: "Look at the plan and the bill of the team.",
    403: "The token may not use this team or project.",
  };
  const more = help[response.status];
  const refusal = new Refused(more ? `${words} ${more}` : words, response.status, said?.code ?? "");
  const seconds = Number(response.headers.get("retry-after") ?? 0);
  refusal.waitMs = Number.isFinite(seconds) ? seconds * 1000 : 0;
  return refusal;
}
