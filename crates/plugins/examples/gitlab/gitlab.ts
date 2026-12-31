// What GitLab answers, as far as it is used here. https://docs.gitlab.com/api/

export interface User {
  id: number;
  username: string;
}

export interface Project {
  id: number;
  path_with_namespace: string;
  /** Empty in a project without commits. */
  default_branch: string | null;
  forked_from_project?: { path_with_namespace: string };
  /** Work in this fork is meant for the fork itself. */
  mr_default_target_self?: boolean;
  /** `merge`, `rebase_merge`, or `ff` for no merge commit. */
  merge_method: string;
  /** `never`, `always`, `default_on` or `default_off`. */
  squash_option: string;
  /** Missing where there can be none. */
  merge_trains_enabled?: boolean;
}

export interface MergeRequest {
  iid: number;
  web_url: string;
  title: string;
  /** `opened`, `closed`, `locked` for a moment while it is merged, or `merged`. */
  state: string;
  draft: boolean;
  author: User | null;
  project_id: number;
  /** Empty if the fork is gone. */
  source_project_id: number | null;
  source_branch: string;
  target_branch: string;
  sha: string | null;
  references: { full: string };
  created_at: string;
  updated_at: string;
  merged_at: string | null;
  closed_at: string | null;
  user_notes_count: number;
  reviewers?: User[];
  has_conflicts: boolean;
  /** Missing before GitLab 15.6. */
  detailed_merge_status?: string;
  /** Only when one is read alone. */
  head_pipeline?: Pipeline | null;
  user?: { can_merge: boolean };
  squash: boolean;
  /** Counts the settings of the project in. */
  squash_on_merge?: boolean;
  should_remove_source_branch?: boolean | null;
  force_remove_source_branch?: boolean | null;
  /** Why the last try to merge it failed. */
  merge_error?: string | null;
}

/** A merge request in a merge train. */
export interface MergeTrainCar {
  status: string;
}

export interface Pipeline {
  id: number;
  project_id: number;
  sha: string;
  status: string;
  web_url: string;
}

export interface Status {
  name: string;
  status: string;
  allow_failure: boolean;
  target_url: string | null;
}

export interface Reviewer {
  user: User;
  state: string;
}

export interface Approvals {
  approved_by: { user: User; approved_at?: string }[];
}

export interface Note {
  id: number;
  body: string;
  author: User;
  created_at: string;
  /** Written by GitLab when something happens. */
  system: boolean;
  resolvable: boolean;
  resolved?: boolean;
  position?: { new_path?: string; old_path?: string; new_line?: number | null; old_line?: number | null };
}

export interface Discussion {
  id: string;
  /** A comment that nobody can reply to. */
  individual_note: boolean;
  notes: Note[];
}

export interface Member {
  id: number;
  access_level: number;
}
