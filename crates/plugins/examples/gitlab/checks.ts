// Whether it can be merged, and what ran for its newest commit.
import { type Asking, PAGE_SIZE, Problem } from "./api.ts";
import type { MergeRequest, Pipeline, Status } from "./gitlab.ts";
import type { Check, Merge, Reason } from "./huxflux.ts";

const MOST_PAGES = 3;

const REASONS: Record<string, Reason> = {
  ci_still_running: "checks_pending",
  conflict: "conflicts",
  discussions_not_resolved: "threads_open",
  draft_status: "draft",
  need_rebase: "behind",
  not_approved: "review_needed",
  requested_changes: "changes_requested",
};

/** GitLab works it out only when someone looks, so the next answer can say more. */
const NOT_YET = new Set(["unchecked", "checking", "preparing", "approvals_syncing"]);

const OTHERS = new Set([
  "commits_status",
  "jira_association_missing",
  "locked_lfs_files",
  "locked_paths",
  "merge_request_blocked",
  "merge_time",
  "not_open",
  "security_policy_pipeline_check",
  "security_policy_violations",
  "status_checks_must_pass",
  "title_regex",
]);

export function mergeOf(one: MergeRequest): Merge {
  const word = one.detailed_merge_status ?? "unknown";
  const no = (reason: Reason, note: string | null = null): Merge => {
    const more: Reason[] = one.has_conflicts && reason !== "conflicts" ? ["conflicts"] : [];
    return { mergeable: "no", reasons: [reason, ...more], note };
  };
  if (word === "mergeable") return { mergeable: "yes", reasons: [], note: null };
  if (word === "ci_must_pass") {
    return no(stateOf(one.head_pipeline?.status ?? "") === "pending" ? "checks_pending" : "checks_failing");
  }
  const reason = Object.hasOwn(REASONS, word) ? REASONS[word] : undefined;
  if (reason) return no(reason);
  if (OTHERS.has(word)) return no("other", word);
  return { mergeable: "unknown", reasons: [], note: NOT_YET.has(word) ? null : word };
}

function stateOf(word: string): Check["state"] {
  switch (word) {
    case "created":
    case "waiting_for_resource":
    case "preparing":
    case "waiting_for_callback":
    case "pending":
    case "running":
    case "scheduled":
      return "pending";
    case "success":
      return "passed";
    case "failed":
      return "failed";
    case "canceled":
    case "canceling":
      return "cancelled";
    case "skipped":
    case "manual":
      // A manual one waits for a person, who may never come.
      return "skipped";
    default:
      return "unknown";
  }
}

function toCheck(name: string, commit: string, word: string, url: string | null, mayFail: boolean): Check {
  const state = stateOf(word);
  // Nobody has to repair it, and the merge request can be merged.
  if (state === "failed" && mayFail) return { name, commit, state: "skipped", url, note: "failed, which is allowed" };
  return { name, commit, state, url, note: state === "unknown" ? word : null };
}

/** A project can hide its jobs from some of those who see its merge requests. */
const isHidden = (error: unknown): boolean => {
  return error instanceof Problem && (error.kind === "not_found" || error.kind === "not_allowed");
};

export async function checksOf(asking: Asking, one: MergeRequest): Promise<Check[]> {
  const [pipeline, commit] = [one.head_pipeline, one.sha];
  if (!pipeline || !commit || !(await isFor(asking, pipeline, commit))) return [];
  const all: Status[] = [];
  let next = "1";
  try {
    for (let page = 0; next !== "" && page < MOST_PAGES; page += 1) {
      const path = `projects/${pipeline.project_id}/repository/commits/${pipeline.sha}/statuses`;
      const answer = await asking.page<Status>(path, { pipeline_id: pipeline.id, page: next });
      all.push(...answer.items);
      next = answer.items.length < PAGE_SIZE ? "" : answer.next;
    }
  } catch (error) {
    if (!isHidden(error)) throw error;
  }
  const checks = all.map((job) => toCheck(job.name, commit, job.status, webLink(job.target_url), job.allow_failure));
  if (checks.length === 0 || next !== "") {
    checks.push(toCheck("Pipeline", commit, pipeline.status, webLink(pipeline.web_url), false));
  }
  return checks;
}

/** Anyone who may report a status chooses its link. */
const webLink = (link: string | null): string | null => (/^https?:\/\//.test(link ?? "") ? link : null);

/** A pipeline can run for the result of the merge, whose commit nobody pushed. Its parents say what it is for. */
async function isFor(asking: Asking, pipeline: Pipeline, commit: string): Promise<boolean> {
  if (pipeline.sha === commit) return true;
  const path = `projects/${pipeline.project_id}/repository/commits/${pipeline.sha}`;
  try {
    return (await asking.get<{ parent_ids: string[] }>(path)).parent_ids.includes(commit);
  } catch (error) {
    if (isHidden(error)) return false;
    throw error;
  }
}
