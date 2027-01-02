// What the hub wants to know, in its own terms. They are the same for every code host.

export interface Repository {
  name: string;
  parent: string | null;
  main_line: string;
}

export interface NewPull {
  from: string;
  line: string;
  base: string;
  title: string;
  text: string;
  draft: boolean;
}

export interface Summary {
  number: number;
  url: string;
  title: string;
  state: "draft" | "open" | "merged" | "closed";
  author: string;
  from: string | null;
  line: string;
  commit: string;
  base: string;
  created_at_ms: number;
  updated_at_ms: number;
  closed_at_ms: number | null;
}

export interface Changes {
  pulls: Summary[];
  cursor: string;
  is_complete: boolean;
}

export type Reason =
  | "conflicts"
  | "checks_failing"
  | "checks_pending"
  | "review_needed"
  | "changes_requested"
  | "threads_open"
  | "behind"
  | "draft"
  | "merge_queue"
  | "not_allowed"
  | "other";

export interface Merge {
  mergeable: "yes" | "no" | "unknown";
  reasons: Reason[];
  /** The host's own words, where ours aren't enough. */
  note: string | null;
  /** It waits, and the host merges it when it is its turn. */
  is_queued?: boolean;
}

export type MergeMethod = "merge" | "squash" | "rebase";

export interface Blocker {
  reason: Reason;
  /** Tells it apart from others with the same reason. */
  name: string | null;
  /** A whole sentence. */
  note: string | null;
  can_skip: boolean;
}

export interface MergeState {
  summary: Summary;
  methods: MergeMethod[];
  usual: MergeMethod | null;
  /** All of them, also those that wouldn't stop this user. */
  blockers: Blocker[];
  may_skip: boolean;
  is_queued: boolean;
  deletes_line: boolean;
}

export interface MergeOrder {
  commit: string;
  method: MergeMethod;
  title: string | null;
  text: string | null;
  joins_queue: boolean;
  skip_requirements: boolean;
}

/** With `pending`, the hub asks again and sends that text along. */
export type Merging = "merged" | "queued" | { pending: string };

export interface Check {
  name: string;
  commit: string;
  state: "pending" | "passed" | "failed" | "cancelled" | "skipped" | "unknown";
  url: string | null;
  note: string | null;
}

export interface Author {
  name: string;
  is_own: boolean;
  is_trusted: boolean;
}

export interface Comment {
  id: string;
  author: Author;
  text: string;
  url: string;
  at_ms: number;
}

export interface Review extends Comment {
  state: "approved" | "changes_requested" | "dismissed" | "unknown";
}

export interface ReviewRequest {
  name: string;
  is_own: boolean;
  is_team: boolean;
}

export interface Thread {
  id: string;
  is_resolved: boolean;
  file: string | null;
  line: number | null;
  comments: Comment[];
}

export interface Details {
  summary: Summary;
  merge: Merge;
  checks: Check[];
  reviews: Review[];
  review_requests: ReviewRequest[];
  threads: Thread[];
  comments: Comment[];
}
