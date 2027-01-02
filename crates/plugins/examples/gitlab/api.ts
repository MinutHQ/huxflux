// Sends requests to GitLab, and says what they cost.

/** What the hub does next depends on the kind. */
export type Kind =
  | "not_found"
  | "not_signed_in"
  | "not_allowed"
  | "rate_limited"
  | "conflict"
  | "newer_commit"
  | "unsupported"
  | "unavailable";

export class Problem extends Error {
  kind: Kind;
  untilMs: number | null;
  /** GitLab's own number, if it answered. */
  status: number | undefined;

  constructor(kind: Kind, message: string, untilMs: number | null = null) {
    super(message);
    this.kind = kind;
    this.untilMs = untilMs;
  }
}

export interface Used {
  cost: number;
  size: number;
  remaining: number;
  resets_at_ms: number;
}

export interface Page<T> {
  items: T[];
  /** Empty on the last page. */
  next: string;
  /** Missing if there are very many. */
  pages: number | undefined;
}

export type Query = Record<string, string | number | boolean | number[]>;

const PATIENCE_MS = 20_000;
const MOST_REDIRECTS = 3;
export const PAGE_SIZE = 100;

/** The requests for one question of the hub. They go out one after the other, as GitLab asks for. */
export class Asking {
  used: Used | undefined;
  #base: URL;
  #token: string;
  #signal: AbortSignal;
  #cost = 0;

  /** `signal` ends it when the hub doesn't wait for the answer any more. */
  constructor(address: string, token: string, signal: AbortSignal) {
    this.#base = new URL(`${address}/api/v4/`);
    this.#token = token;
    this.#signal = signal;
  }

  async get<T>(path: string, query: Query = {}): Promise<T> {
    return (await this.#send<T>("GET", path, query)).body;
  }

  async page<T>(path: string, query: Query = {}): Promise<Page<T>> {
    const { body, headers } = await this.#send<T[]>("GET", path, { per_page: PAGE_SIZE, ...query });
    if (!Array.isArray(body)) throw new Problem("unavailable", "GitLab's answer isn't a list.");
    const pages = Number(headers.get("x-total-pages") ?? Number.NaN);
    return { items: body, next: headers.get("x-next-page") ?? "", pages: Number.isNaN(pages) ? undefined : pages };
  }

  async post<T>(path: string, body: object): Promise<T> {
    return (await this.#send<T>("POST", path, {}, body)).body;
  }

  async put<T>(path: string, body: object): Promise<T> {
    return (await this.#send<T>("PUT", path, {}, body)).body;
  }

  async delete(path: string): Promise<void> {
    await this.#send("DELETE", path, {});
  }

  async #send<T>(method: string, path: string, query: Query, body?: object): Promise<{ body: T; headers: Headers }> {
    let url = new URL(path, this.#base);
    for (const [name, value] of Object.entries(query)) {
      for (const one of Array.isArray(value) ? value : [value]) url.searchParams.append(name, String(one));
    }
    for (let redirects = 0; ; redirects += 1) {
      const { response, text } = await this.#exchange(url, method, body);
      const to = response.headers.get("location");
      // A project that was renamed answers reads with its new place.
      if (method === "GET" && response.status >= 300 && response.status < 400 && to && redirects < MOST_REDIRECTS) {
        url = this.#own(new URL(to, url));
        continue;
      }
      const answer = parsed(text);
      if (!response.ok) throw Object.assign(refused(response, answer), { status: response.status });
      if (answer === undefined && response.status !== 204) {
        throw new Problem("unavailable", `${this.#base.host} didn't answer like GitLab. Check the address.`);
      }
      return { body: answer as T, headers: response.headers };
    }
  }

  async #exchange(url: URL, method: string, body?: object): Promise<{ response: Response; text: string }> {
    this.#cost += 1;
    const headers: Record<string, string> = { "PRIVATE-TOKEN": this.#token };
    if (body) headers["content-type"] = "application/json";
    try {
      const response = await fetch(url, {
        method,
        headers,
        body: body && JSON.stringify(body),
        // `fetch` would send the token to wherever it is sent.
        redirect: "manual",
        signal: AbortSignal.any([this.#signal, AbortSignal.timeout(PATIENCE_MS)]),
      });
      this.#count(response.headers);
      return { response, text: await response.text() };
    } catch (error) {
      const cause = error instanceof Error && error.cause instanceof Error ? error.cause : error;
      throw new Problem("unavailable", `GitLab can't be reached: ${String(cause)}`);
    }
  }

  #own(url: URL): URL {
    if (url.origin === this.#base.origin && url.pathname.startsWith(this.#base.pathname)) return url;
    throw new Problem("unavailable", `GitLab sent the request on to ${url.origin}, which may not get the token.`);
  }

  /** Not every answer says what is left, and a GitLab without limits never does. */
  #count(headers: Headers): void {
    const [size, remaining, reset] = ["limit", "remaining", "reset"].map((name) => {
      return Number(headers.get(`ratelimit-${name}`) ?? Number.NaN);
    });
    if (size !== undefined && remaining !== undefined && reset !== undefined && size + remaining + reset >= 0) {
      this.used = { cost: 0, size, remaining, resets_at_ms: reset * 1000 };
    }
    if (this.used) this.used.cost = this.#cost;
  }
}

function parsed(text: string): unknown {
  try {
    return JSON.parse(text);
  } catch {
    return undefined;
  }
}

/** GitLab says why as text, as a list, or as lists by field. */
function said(answer: unknown): string {
  if (typeof answer === "string") return answer;
  if (Array.isArray(answer)) return answer.map(said).join(" ");
  if (typeof answer !== "object" || answer === null) return "";
  const { message, error, error_description: more } = answer as Record<string, unknown>;
  if (message ?? more ?? error) return said(message ?? more ?? error);
  return Object.entries(answer)
    .map(([field, why]) => `${field}: ${said(why)}`)
    .join(" ");
}

function refused({ status, headers }: Response, answer: unknown): Problem {
  const words = said(answer) || `status ${status}`;
  const message = `GitLab says: ${words}`;
  if (status === 429) {
    const seconds = Number(headers.get("retry-after") ?? Number.NaN);
    return new Problem("rate_limited", message, Number.isNaN(seconds) ? null : Date.now() + seconds * 1000);
  }
  if (status === 401) {
    return new Problem("not_signed_in", `${message}. The token is missing or wrong, or has ended.`);
  }
  if (status === 403) {
    const isScope = JSON.stringify(answer ?? "").includes("insufficient_scope");
    return new Problem("not_allowed", isScope ? `${message} To open or change merge requests, it needs the scope api.` : message);
  }
  if (status === 404) return new Problem("not_found", message);
  if (status === 400 || status === 409 || status === 422) return new Problem("conflict", message);
  return new Problem("unavailable", message);
}
