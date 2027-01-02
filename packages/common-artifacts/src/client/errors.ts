export type ConnectionProblem =
  /** This can't be the address of a server, or it leads into a private network. */
  | "bad_address"
  /** No answer. Trying again can help. */
  | "unreachable"
  /** What answered isn't a home for artifacts, or it's broken. */
  | "wrong_answer"
  /** It wants to send the client somewhere else, which isn't allowed here. */
  | "redirected"

/** The connection failed. If the home answered with a refusal, it's an `ArtifactError` instead. */
export class ConnectionError extends Error {
  readonly why: ConnectionProblem

  constructor(why: ConnectionProblem, message: string, options?: ErrorOptions) {
    super(message, options)
    this.name = "ConnectionError"
    this.why = why
  }
}
