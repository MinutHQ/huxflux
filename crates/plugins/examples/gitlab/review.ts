// Drafts, asking for reviews, and deleting a branch after a merge.
import { type Asking, Problem } from "./api.ts";
import type { MergeRequest } from "./gitlab.ts";
import type { Summary } from "./huxflux.ts";
import { findOne } from "./merging.ts";
import { project, summaryOf } from "./pulls.ts";

/** A draft is nothing but a word at the start of the title. */
const DRAFT = /^\s*((\[draft\]|\(draft\)|draft:)\s*)+/i;

export async function setDraft(asking: Asking, repository: string, number: number, draft: boolean): Promise<Summary> {
  const one = await findOne(asking, repository, number);
  if (one.state !== "opened") throw new Problem("conflict", "It isn't open any more.");
  if (one.draft === draft) return summaryOf(asking, one);
  const plain = one.title.replace(DRAFT, "");
  const title = draft ? `Draft: ${plain}` : plain;
  const changed = await asking.put<MergeRequest>(`projects/${one.project_id}/merge_requests/${number}`, { title });
  if (changed.draft !== draft) throw new Problem("conflict", "GitLab didn't change whether it is a draft.");
  return summaryOf(asking, changed);
}

/** The API can only add people. This also asks those again who gave a review already. */
export async function askReviewers(asking: Asking, repository: string, number: number, names: string[]): Promise<null> {
  if (names.length === 0 || !names.every((name) => /^\w[\w.-]*$/.test(name))) {
    throw new Problem("conflict", "One of the names isn't the name of a person.");
  }
  const body = `/request_review ${names.map((name) => `@${name}`).join(" ")}`;
  await asking.post(`${project(repository)}/merge_requests/${number}/notes`, { body });
  return null;
}

export async function deleteLine(asking: Asking, repository: string, line: string, commit: string): Promise<null> {
  const path = `${project(repository)}/repository/branches/${encodeURIComponent(line)}`;
  try {
    const found = await asking.get<{ commit: { id: string } }>(path);
    if (found.commit.id !== commit) throw new Problem("newer_commit", "It has newer commits, so it stays.");
    await asking.delete(path);
  } catch (error) {
    // Someone else, or GitLab itself, was faster.
    if (!(error instanceof Problem && error.kind === "not_found")) throw error;
  }
  return null;
}
