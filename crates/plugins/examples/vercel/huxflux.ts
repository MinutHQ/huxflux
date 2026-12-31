// What the hub asks for, in its own terms. They are the same for every service.

/** Do it again as often as it comes: the hub repeats what it got no answer to. */
export interface Order {
  id: string;
  name: string;
  /** Empty for the service's usual one. */
  image: string;
  /** The service itself has to end it soon after this, also if the hub is away. */
  ends_at_ms: number;
  /** `null` for the whole internet. */
  network: string[] | null;
  /** Added to requests outside of the sandbox. They must never get into it. */
  credentials: { hosts: string[]; header: string; value: string }[];
  environment: Record<string, string>;
  /** A folder with `huxflux` and `hux`, and which ones these are. */
  programs: string;
  version: string;
  /** For the file `code`, next to the programs. Without it, the runner that was there goes on. */
  code: string | null;
  /** For the file `run.sh`, which starts the runner and ends the one before. */
  script: string;
}

export interface Found {
  id: string;
  is_running: boolean;
  since_ms: number | null;
}
