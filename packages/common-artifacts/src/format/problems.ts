import { ArtifactError } from "../errors.ts"

export type Rule =
  | "json"
  | "type"
  | "format"
  | "id"
  | "empty"
  | "kind"
  | "path"
  | "twice"
  | "not_a_file"
  | "size"
  | "sha256"
  | "collection"

export interface Problem {
  /** Where it is, such as `files[2].path`. Empty for the whole manifest. */
  field: string
  /** Stays the same, for programs. */
  rule: Rule
  /** For people and agents, such as `must not contain ".."`. */
  text: string
}

const MOST_SHOWN = 10

/** Has everything that is wrong, so that it can be put right at once. */
export class ManifestError extends ArtifactError {
  readonly problems: Problem[]

  constructor(problems: Problem[]) {
    const lines = problems.slice(0, MOST_SHOWN).map(({ field, text }) => (field ? `${field}: ${text}` : text))
    const more = problems.length - lines.length
    super("invalid", more > 0 ? `${lines.join("\n")}\nand ${more} more` : lines.join("\n"))
    this.name = "ManifestError"
    this.problems = problems
  }
}
