// What a merge needs, and merging. GitLab has no way past its requirements, so there is none here either.
import { type Asking, Problem } from "./api.ts";
import { checksOf, mergeOf } from "./checks.ts";
import type { MergeRequest, MergeTrainCar, Project } from "./gitlab.ts";
import type { Blocker, MergeMethod, MergeOrder, MergeState, Merging, Reason } from "./huxflux.ts";
import { project, summaryOf } from "./pulls.ts";

/** Projects that merge in a train, as far as someone wanted to merge there. */
const withTrains = new Set<number>();

const WORDS: Record<string, string> = {
  commits_status: "The branch is gone or has no commits.",
  jira_association_missing: "It has to name a Jira issue.",
  locked_lfs_files: "Someone has locked a file that it changes.",
  locked_paths: "Someone has locked a file that it changes.",
  merge_request_blocked: "Another merge request has to be merged first.",
  merge_time: "It can't be merged before a time that someone has set.",
  not_open: "It isn't open.",
  security_policy_pipeline_check: "A security policy isn't met.",
  security_policy_violations: "A security policy isn't met.",
  status_checks_must_pass: "An outside service hasn't said yet that it is fine.",
  title_regex: "Its title doesn't have the form that the project wants.",
};

export async function findOne(asking: Asking, repository: string, number: number): Promise<MergeRequest> {
  return asking.get<MergeRequest>(`${project(repository)}/merge_requests/${number}`);
}

const trainOf = (one: MergeRequest): string => `projects/${one.project_id}/merge_trains/merge_requests/${one.iid}`;

/** Whether it waits in a train. Costs a request only where there are trains. */
export async function isInTrain(asking: Asking, one: MergeRequest): Promise<boolean> {
  if (one.state !== "opened" || !withTrains.has(one.project_id)) return false;
  try {
    const { status } = await asking.get<MergeTrainCar>(trainOf(one));
    return ["idle", "fresh", "stale", "merging"].includes(status);
  } catch (error) {
    if (error instanceof Problem && error.kind === "not_found") return false;
    throw error;
  }
}

async function usesTrains(asking: Asking, one: MergeRequest): Promise<Project> {
  const found = await asking.get<Project>(`projects/${one.project_id}`);
  if (found.merge_trains_enabled) withTrains.add(one.project_id);
  else withTrains.delete(one.project_id);
  return found;
}

function methodsOf({ merge_method: way, squash_option: squash }: Project): MergeMethod[] {
  const whole: MergeMethod = way === "ff" ? "rebase" : "merge";
  if (squash === "always") return ["squash"];
  return squash === "never" ? [whole] : [whole, "squash"];
}

export async function findMergeState(asking: Asking, repository: string, number: number): Promise<MergeState> {
  const one = await findOne(asking, repository, number);
  const settings = await usesTrains(asking, one);
  const methods = methodsOf(settings);
  const [first] = methods;
  return {
    summary: await summaryOf(asking, one),
    methods,
    usual: (one.squash_on_merge ?? one.squash) && methods.includes("squash") ? "squash" : (first ?? null),
    blockers: await blockersOf(asking, one),
    may_skip: false,
    is_queued: await isInTrain(asking, one),
    deletes_line: one.should_remove_source_branch ?? one.force_remove_source_branch ?? false,
  };
}

/** GitLab names one reason at a time, so solving it can show the next. */
async function blockersOf(asking: Asking, one: MergeRequest): Promise<Blocker[]> {
  const { mergeable, reasons, note } = mergeOf(one);
  const found: Blocker[] = [];
  const add = (reason: Reason, name: string | null = null, words: string | null = null) => {
    if (!found.some((other) => other.reason === reason && other.name === name)) {
      found.push({ reason, name, note: words, can_skip: false });
    }
  };
  for (const reason of reasons) {
    const state = reason === "checks_failing" ? "failed" : "pending";
    const isCheck = reason === "checks_failing" || reason === "checks_pending";
    const checks = isCheck ? (await checksOf(asking, one)).filter((check) => check.state === state) : [];
    for (const check of checks) add(reason, check.name);
    if (reason === "other") add(reason, note, WORDS[note ?? ""] ?? `GitLab says: ${note}.`);
    else if (checks.length === 0) add(reason);
  }
  if (one.draft) add("draft");
  if (one.user?.can_merge === false) add("not_allowed");
  if (mergeable === "unknown") {
    const words = "GitLab hasn't worked out yet whether it can be merged. Try again in a moment.";
    add("other", "not_ready", note ? `GitLab says: ${note}.` : words);
  }
  if (withTrains.has(one.project_id)) add("merge_queue");
  return found;
}

export async function merge(asking: Asking, repository: string, number: number, order: MergeOrder): Promise<Merging> {
  if (order.skip_requirements) throw new Problem("unsupported", "GitLab has no way to merge past its requirements.");
  const one = await findOne(asking, repository, number);
  const known = settled(one);
  if (known) return known;
  if (one.sha !== order.commit) throw new Problem("newer_commit", "There is a newer commit.");
  const { merge_trains_enabled: hasTrains = false } = await usesTrains(asking, one);
  // An ordinary merge would go past the train without a word.
  if (hasTrains !== order.joins_queue) {
    throw new Problem("conflict", hasTrains ? "It has to go through the merge train." : "There is no merge train.");
  }
  const squash = order.method === "squash";
  try {
    if (hasTrains) {
      await asking.post(trainOf(one), { sha: order.commit, squash });
      return "queued";
    }
    const merged = await asking.put<MergeRequest>(`projects/${one.project_id}/merge_requests/${one.iid}/merge`, {
      sha: order.commit,
      squash,
      ...messageOf(one, order),
    });
    return settled(merged) ?? { pending: "merge" };
  } catch (error) {
    throw explained(error);
  }
}

/** One text, whose first line is the title. */
function messageOf(one: MergeRequest, { method, title, text }: MergeOrder): Record<string, string> {
  if (title === null && text === null) return {};
  const message = [title ?? one.title, text].filter((part) => part).join("\n\n");
  return { [method === "squash" ? "squash_commit_message" : "merge_commit_message"]: message };
}

/** Here these say something else than elsewhere. Reading worked just before, so the token is fine. */
function explained(error: unknown): unknown {
  if (!(error instanceof Problem)) return error;
  if (error.status === 401) return new Problem("not_allowed", "GitLab says that you may not merge this.");
  if (error.status === 405) return new Problem("conflict", "GitLab says that it can't be merged as it is.");
  if (error.status === 409) return new Problem("newer_commit", error.message);
  return error;
}

/** `undefined` while it can still be merged. */
function settled(one: MergeRequest): Merging | undefined {
  if (one.state === "merged") return "merged";
  if (one.state === "closed") throw new Problem("conflict", "It is closed.");
  return undefined;
}

export async function findMerging(asking: Asking, repository: string, number: number): Promise<Merging> {
  const one = await findOne(asking, repository, number);
  if (one.merge_error) throw new Problem("conflict", `GitLab says: ${one.merge_error}`);
  return settled(one) ?? { pending: "merge" };
}
