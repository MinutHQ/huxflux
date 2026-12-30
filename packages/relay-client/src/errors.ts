/** Something that the user or the app can react to, by its code. */
export class RemoteError extends Error {
  readonly code: string

  constructor(code: string, message: string) {
    super(message)
    this.name = "RemoteError"
    this.code = code
  }
}

export function codeOf(error: unknown): string | undefined {
  if (typeof error !== "object" || error === null || !("code" in error)) return undefined
  return typeof error.code === "string" ? error.code : undefined
}

/** Turns an answer that says no into an error with the hub's own code. */
export async function refusal(answer: Response): Promise<RemoteError> {
  const fallback = new RemoteError("refused", `The hub answered ${answer.status}.`)
  const content = (await answer.json().catch(() => null)) as { error?: { code?: unknown; message?: unknown } } | null
  const { code, message } = content?.error ?? {}
  return typeof code === "string" && typeof message === "string" ? new RemoteError(code, message) : fallback
}
