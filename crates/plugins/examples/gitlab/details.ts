// Everything about some merge requests: checks, reviews and comments.
import { type Asking, Problem } from "./api.ts";
import { checksOf, mergeOf } from "./checks.ts";
import type { Approvals, Discussion, Member, MergeRequest, Note, Project, Reviewer, User } from "./gitlab.ts";
import type { Author, Comment, Details, Review, ReviewRequest, Thread } from "./huxflux.ts";
import { isInTrain } from "./merging.ts";
import { project, summaryOf } from "./pulls.ts";

/** Pages of comments: the first, and the newest. */
const MOST_PAGES = 10;
/** GitLab's level for those who may push. */
const DEVELOPER = 30;
const MOST_MEMBERS = 100;

let ownId: number | undefined;

interface Read {
  one: MergeRequest;
  discussions: Discussion[];
  approvals: Approvals;
  reviewers: Reviewer[];
}

type Who = (user: User) => Author;

export async function findDetails(asking: Asking, repository: string, numbers: number[]): Promise<Details[]> {
  const read: Read[] = [];
  for (const number of numbers) {
    const one = await findOne(asking, repository, number);
    if (one) read.push(await readMore(asking, one));
  }
  // Without this, a project that is gone would look like one without merge requests.
  if (read.length === 0) await asking.get<Project>(project(repository));
  const who = await whoIsWho(asking, read);
  const found: Details[] = [];
  for (const all of read) {
    const { one, discussions } = all;
    found.push({
      summary: await summaryOf(asking, one),
      merge: { ...mergeOf(one), is_queued: await isInTrain(asking, one) },
      checks: await checksOf(asking, one),
      reviews: reviewsOf(all, who),
      review_requests: requestsOf(all, who),
      threads: discussions.filter((some) => !some.individual_note).flatMap((some) => threadOf(one, some, who)),
      comments: discussions.filter((some) => some.individual_note).flatMap((some) => commentsOf(one, some, who)),
    });
  }
  return found;
}

async function findOne(asking: Asking, repository: string, number: number): Promise<MergeRequest | undefined> {
  try {
    return await asking.get<MergeRequest>(`${project(repository)}/merge_requests/${number}`);
  } catch (error) {
    if (error instanceof Problem && error.kind === "not_found") return undefined;
    throw error;
  }
}

async function readMore(asking: Asking, one: MergeRequest): Promise<Read> {
  // By ID, because each request with an old name would need a second one.
  const path = `projects/${one.project_id}/merge_requests/${one.iid}`;
  const approvals = await asking.get<Approvals>(`${path}/approvals`);
  const reviewers = one.reviewers?.length ? (await asking.page<Reviewer>(`${path}/reviewers`)).items : [];
  // Only GitLab's own notes say when someone asked for changes, and the count leaves them out.
  const needsTime = ({ state: word }: Reviewer) => !["approved", undefined].includes(stateOf(word));
  const isQuiet = one.user_notes_count === 0 && !reviewers.some(needsTime);
  return { one, approvals, reviewers, discussions: isQuiet ? [] : await discussionsOf(asking, `${path}/discussions`) };
}

/** The oldest comes first, so the newest are on the last pages. */
async function discussionsOf(asking: Asking, path: string): Promise<Discussion[]> {
  const first = await asking.page<Discussion>(path);
  const last = first.pages ?? MOST_PAGES;
  const all = [...first.items];
  for (let page = Math.max(2, last - MOST_PAGES + 2); page <= last; page += 1) {
    all.push(...(await asking.page<Discussion>(path, { page })).items);
  }
  return all;
}

async function whoIsWho(asking: Asking, read: Read[]): Promise<Who> {
  const users = read.flatMap(({ discussions, approvals, reviewers }) => [
    ...discussions.flatMap((all) => all.notes.filter((note) => !note.system).map((note) => note.author.id)),
    ...approvals.approved_by.map((approval) => approval.user.id),
    ...reviewers.map((reviewer) => reviewer.user.id),
  ]);
  const ids = [...new Set(users)];
  const trusted = new Set<number>();
  if (ids.length > 0) ownId ??= (await asking.get<User>("user")).id;
  for (let start = 0; start < ids.length; start += MOST_MEMBERS) {
    const some = ids.slice(start, start + MOST_MEMBERS);
    const path = `projects/${read[0]?.one.project_id}/members/all`;
    const { items } = await asking.page<Member>(path, { "user_ids[]": some });
    for (const member of items) if (member.access_level >= DEVELOPER) trusted.add(member.id);
  }
  return (user) => ({ name: user.username, is_own: user.id === ownId, is_trusted: trusted.has(user.id) });
}

const linkTo = (one: MergeRequest, note: Note): string => `${one.web_url}#note_${note.id}`;

function commentsOf(one: MergeRequest, discussion: Discussion, who: Who): Comment[] {
  return discussion.notes
    .filter((note) => !note.system)
    .map((note) => ({
      id: String(note.id),
      author: who(note.author),
      text: note.body,
      url: linkTo(one, note),
      at_ms: Date.parse(note.created_at),
    }));
}

function threadOf(one: MergeRequest, discussion: Discussion, who: Who): Thread[] {
  const comments = commentsOf(one, discussion, who);
  if (comments.length === 0) return [];
  const questions = discussion.notes.filter((note) => note.resolvable);
  const position = discussion.notes[0]?.position;
  return [
    {
      id: discussion.id,
      is_resolved: questions.length > 0 && questions.every((note) => note.resolved),
      file: position?.new_path ?? position?.old_path ?? null,
      line: position?.new_line ?? position?.old_line ?? null,
      comments,
    },
  ];
}

/** GitLab's note about it, which has the time that the state doesn't have. */
const NOTES: Partial<Record<Review["state"], string>> = {
  approved: "approved this merge request",
  changes_requested: "requested changes",
  dismissed: "unapproved this merge request",
};

function stateOf(word: string): Review["state"] | undefined {
  switch (word) {
    case "approved":
      return "approved";
    case "requested_changes":
      return "changes_requested";
    case "unapproved":
      return "dismissed";
    // What they wrote is among the comments.
    case "unreviewed":
    case "review_started":
    case "reviewed":
    case "review_failed":
      return undefined;
    default:
      return "unknown";
  }
}

function requestsOf({ reviewers }: Read, who: Who): ReviewRequest[] {
  const waiting = reviewers.filter(({ state }) => state === "unreviewed" || state === "review_started");
  return waiting.map(({ user }) => ({ name: user.username, is_own: who(user).is_own, is_team: false }));
}

function reviewsOf({ one, approvals, reviewers, discussions }: Read, who: Who): Review[] {
  const notes = discussions.flatMap((all) => all.notes).filter((note) => note.system);
  const review = (user: User, state: Review["state"], word: string, approvedAt?: string): Review => {
    const words = NOTES[state];
    const isAbout = (note: Note) => note.author.id === user.id && words !== undefined && note.body.startsWith(words);
    const note = notes.filter(isAbout).at(-1);
    // The hub tells an agent once about each ID, so another review by the same person needs another one.
    const at = approvedAt ?? note?.created_at;
    return {
      id: `${user.id}:${state}:${at ?? ""}`,
      author: who(user),
      state,
      text: state === "unknown" ? word : "",
      url: note ? linkTo(one, note) : one.web_url,
      at_ms: Date.parse(at ?? one.updated_at),
    };
  };
  const approved = approvals.approved_by.map(({ user, approved_at: at }) => review(user, "approved", "", at));
  const hasApproved = (user: User) => approvals.approved_by.some((approval) => approval.user.id === user.id);
  const others = reviewers.flatMap(({ user, state: word }) => {
    const state = stateOf(word);
    return state && !(state === "approved" && hasApproved(user)) ? [review(user, state, word)] : [];
  });
  return [...approved, ...others];
}
