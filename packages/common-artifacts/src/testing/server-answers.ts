import { same } from "./host-kit.ts"

export interface Description {
  versions: number[]
  name: string
  api: string
  features: string[]
  auth: string[]
  limits: Record<"fileBytes" | "versionBytes" | "files" | "manifestBytes", number> & { recordBytes?: number; records?: number }
}

export interface Named {
  id?: string
  name: string
  system?: string
}

export interface By {
  person?: Named
  agent?: Named
}

/** An artifact as in 4.3 of the specification. */
export interface Row {
  id: string
  space?: string
  title: string
  kind: string
  current: string
  updatedAt: string
  access: { can: string[]; agents: string[]; visibleTo: string }
  updatedBy?: By
  owner?: Named
  me?: string
}

export interface Version {
  id: string
  basedOn: string | null
  by?: By
  createdAt: string
  deleted?: boolean
}

export interface Problem {
  code?: string
  detail?: string
  sha256?: string[]
  current?: string
  updatedBy?: By
}

const STATUS = {
  invalid: 400, not_signed_in: 401, not_allowed: 403, not_found: 404, gone: 410,
  conflict: 409, missing_files: 409, too_large: 413, invalid_range: 416, rate_limited: 429, internal: 500,
}
export type Code = keyof typeof STATUS

export class Answer {
  readonly status: number
  readonly headers: Headers
  readonly bytes: Uint8Array

  private constructor(status: number, headers: Headers, bytes: Uint8Array) {
    this.status = status
    this.headers = headers
    this.bytes = bytes
  }

  static async of(response: Response): Promise<Answer> {
    return new Answer(response.status, response.headers, new Uint8Array(await response.arrayBuffer()))
  }

  get text(): string {
    return new TextDecoder().decode(this.bytes)
  }

  /** `Type` is what the specification says. The tests compare each field that they use. */
  json<Type>(): Type {
    try {
      return JSON.parse(this.text) as Type
    } catch {
      throw new Error(`The answer with status ${this.status} isn't JSON: ${this.text.slice(0, 200)}`)
    }
  }

  is(status: number, what: string): this {
    if (this.status === status) return this
    throw new Error(`${what}: expected status ${status}, got ${this.status} ${this.text.slice(0, 200)}`)
  }

  type(): string {
    return (this.headers.get("content-type") ?? "").split(";")[0]?.trim().toLowerCase() ?? ""
  }
}

/** Every refusal has the same form. */
export function refused(answer: Answer, code: Code, what: string): Problem {
  answer.is(STATUS[code], `${what}, which has to be ${code}`)
  same(answer.type(), "application/problem+json", `${what}: the type of the answer`)
  const problem = answer.json<Problem>()
  same(problem.code, code, `${what}: code`)
  return problem
}

export function check(isRight: boolean, what: string): void {
  if (!isRight) throw new Error(what)
}
