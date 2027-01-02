// Projects and lists of merge requests.
import { type Asking, PAGE_SIZE, Problem, type Query } from "./api.ts";
import type { MergeRequest, Project } from "./gitlab.ts";
import type { Changes, NewPull, Repository, Summary } from "./huxflux.ts";

const MOST_PAGES = 3;
const HOUR_MS = 3_600_000;
/** Each fork that is new to us takes a request to learn its name. */
const MOST_NEW_FORKS = 30;

/** Names of projects by ID. They can change, so they are asked for again after an hour. */
const names = new Map<number, { name: string | null; untilMs: number }>();

/** The project in the address of a request, where a name is one part of the path. */
export function project(repository: string): string {
  if (!/^[\w.-]+(\/[\w.-]+)+$/.test(repository)) {
    throw new Problem("not_found", `"${repository}" isn't the name of a project.`);
  }
  return `projects/${encodeURIComponent(repository)}`;
}

export async function findRepository(asking: Asking, repository: string): Promise<Repository> {
  const found = await asking.get<Project>(project(repository));
  const parent = found.mr_default_target_self ? undefined : found.forked_from_project;
  return {
    name: found.path_with_namespace,
    parent: parent?.path_with_namespace ?? null,
    main_line: found.default_branch ?? "main",
  };
}

/** The project that has the work. `undefined` if finding out takes one request too many. */
async function nameOf(asking: Asking, one: MergeRequest, mayAsk: () => boolean): Promise<string | null | undefined> {
  const id = one.source_project_id;
  if (id === null) return null;
  if (id === one.project_id) return one.references.full.split("!")[0] ?? null;
  const known = names.get(id);
  if (known && known.untilMs > Date.now()) return known.name;
  if (!mayAsk()) return undefined;
  const name = await asking.get<Project>(`projects/${id}`).then(
    (found) => found.path_with_namespace,
    (error: unknown) => {
      if (error instanceof Problem && error.kind === "not_found") return null;
      throw error;
    },
  );
  names.set(id, { name, untilMs: Date.now() + HOUR_MS });
  return name;
}

function stateOf(one: MergeRequest): Summary["state"] {
  if (one.state === "merged" || one.state === "closed") return one.state;
  return one.draft ? "draft" : "open";
}

const ms = (time: string): number => Date.parse(time);

export async function summaryOf(asking: Asking, one: MergeRequest): Promise<Summary> {
  return toSummary(one, (await nameOf(asking, one, () => true)) ?? null);
}

function toSummary(one: MergeRequest, from: string | null): Summary {
  const state = stateOf(one);
  const closed = state === "merged" ? one.merged_at : state === "closed" ? one.closed_at : null;
  return {
    number: one.iid,
    url: one.web_url,
    title: one.title,
    state,
    author: one.author?.username ?? "ghost",
    from,
    line: one.source_branch,
    commit: one.sha ?? "",
    base: one.target_branch,
    created_at_ms: ms(one.created_at),
    updated_at_ms: ms(one.updated_at),
    closed_at_ms: closed === null ? null : ms(closed),
  };
}

/** The time of the newest change, and which ones had it. GitLab lists those again. */
interface Cursor {
  newest: string;
  known: number[];
}

function parseCursor(text: string | null): Cursor | undefined {
  const [newest, known] = (text ?? "").split(" ");
  if (!newest || !known || !/^\d{4}-\d\d-\d\dT[\d:.]+(Z|[+-][\d:]+)$/.test(newest)) return undefined;
  return { newest, known: known.split(",").map(Number) };
}

export async function findChanges(asking: Asking, repository: string, text: string | null): Promise<Changes> {
  const cursor = parseCursor(text);
  const query: Query = { state: "all", scope: "all", order_by: "updated_at", sort: "desc" };
  if (cursor) query.updated_after = cursor.newest;
  const found = new Map<number, MergeRequest>();
  let next = "1";
  for (let page = 0; next !== "" && page < (cursor ? MOST_PAGES : 1); page += 1) {
    const answer = await asking.page<MergeRequest>(`${project(repository)}/merge_requests`, { ...query, page: next });
    // One that changes in the meantime moves the others down, so the same can be on two pages.
    for (const one of answer.items) if (!found.has(one.iid)) found.set(one.iid, one);
    next = answer.items.length < PAGE_SIZE ? "" : answer.next;
  }
  const all = [...found.values()];
  const newest = all[0]?.updated_at ?? cursor?.newest;
  const known = all.filter((one) => one.updated_at === newest).map((one) => one.iid);
  const isNew = (one: MergeRequest) => one.updated_at !== cursor?.newest || !cursor.known.includes(one.iid);

  let asked = 0;
  const mayAsk = () => (asked += 1) <= MOST_NEW_FORKS;
  const pulls: Summary[] = [];
  let isComplete = next === "";
  for (const one of all.filter(isNew)) {
    const from = await nameOf(asking, one, mayAsk);
    if (from === undefined) isComplete = false;
    else pulls.push(toSummary(one, from));
  }
  const reached = newest && known.length > 0 ? `${newest} ${known.join(",")}` : (text ?? "");
  return { pulls, cursor: reached, is_complete: isComplete };
}

export async function open(asking: Asking, repository: string, pull: NewPull): Promise<Summary> {
  const to = await asking.get<Project>(project(repository));
  const from = pull.from === repository ? to : await asking.get<Project>(project(pull.from));
  const existing = async (): Promise<Summary | undefined> => {
    const { items } = await asking.page<MergeRequest>(`projects/${to.id}/merge_requests`, {
      state: "opened",
      scope: "all",
      source_branch: pull.line,
      target_branch: pull.base,
      source_project_id: from.id,
    });
    return items[0] && summaryOf(asking, items[0]);
  };
  const before = await existing();
  if (before) return before;
  try {
    const made = await asking.post<MergeRequest>(`projects/${from.id}/merge_requests`, {
      source_branch: pull.line,
      target_branch: pull.base,
      target_project_id: to.id,
      title: pull.draft ? `Draft: ${pull.title}` : pull.title,
      description: pull.text,
    });
    return await summaryOf(asking, made);
  } catch (error) {
    // Someone else can have opened it at the same time.
    const other = error instanceof Problem && error.kind === "conflict" ? await existing() : undefined;
    if (other) return other;
    throw error;
  }
}
