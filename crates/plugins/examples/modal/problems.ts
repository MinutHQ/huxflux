// Says what went wrong, and what the user can do about it.

export class Problem extends Error {
  /** What the hub should do about it, if that isn't to try again. */
  readonly kind: string | undefined;

  constructor(message: string, kind?: string) {
    super(message);
    this.kind = kind;
  }
}

/** As gRPC numbers them. */
const DENIED = 7;
const EXHAUSTED = 8;
const UNAVAILABLE = 14;
const UNAUTHENTICATED = 16;

const ADVICE: Record<number, string> = {
  [DENIED]: "Modal doesn't allow that. Check what this token may do.",
  [EXHAUSTED]: "Modal has reached a limit of your plan or your budget.",
  [UNAVAILABLE]: "Modal can't be reached.",
  [UNAUTHENTICATED]: "Modal doesn't accept the token. Create a new one, and give both parts of it to this plugin.",
};

export function explain(error: unknown): string {
  if (error instanceof Problem) return error.message;
  if (!(error instanceof Error)) return "The plugin failed.";
  const { code, details } = error as { code?: unknown; details?: unknown };
  const advice = typeof code === "number" ? ADVICE[code] : undefined;
  const said = typeof details === "string" && details ? details : error.message;
  return advice ? `${advice} It said: ${said}` : `Modal failed: ${said}`;
}
