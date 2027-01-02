import { ArtifactError } from "../../errors.ts"

/** The size that the client says, if it does. */
export function sizeOf(request: Request): number | undefined {
  const length = request.headers.get("content-length")
  if (length === null) return undefined
  const size = Number(length)
  if (/^\d+$/.test(length) && Number.isSafeInteger(size)) return size
  throw new ArtifactError("invalid", "Content-Length: must be a number of bytes")
}

async function textOf(request: Request, most: number): Promise<string> {
  const refusal = () => new ArtifactError("too_large", `The request has more than ${most} bytes.`)
  if ((sizeOf(request) ?? 0) > most) throw refusal()
  const chunks: Uint8Array<ArrayBuffer>[] = []
  let size = 0
  const reader = request.body?.getReader()
  for (let next = await reader?.read(); next && !next.done; next = await reader?.read()) {
    size += next.value.length
    if (size > most) {
      await reader?.cancel().catch(() => undefined)
      throw refusal()
    }
    chunks.push(new Uint8Array(next.value))
  }
  return new TextDecoder("utf-8", { fatal: true }).decode(await new Blob(chunks).arrayBuffer())
}

export async function fieldsOf(request: Request, most: number): Promise<Record<string, unknown>> {
  let fields: unknown
  try {
    fields = JSON.parse(await textOf(request, most))
  } catch (error) {
    if (error instanceof ArtifactError) throw error
    throw new ArtifactError("invalid", "The request must be a JSON object.")
  }
  if (typeof fields === "object" && fields !== null && !Array.isArray(fields)) return fields as Record<string, unknown>
  throw new ArtifactError("invalid", "The request must be a JSON object.")
}

export function textField(fields: Record<string, unknown>, name: string): string {
  const value = fields[name]
  if (typeof value === "string") return value
  throw new ArtifactError("invalid", `${name}: ${value === undefined ? "is missing" : "must be a text"}`)
}

export function listField(fields: Record<string, unknown>, name: string): string[] {
  const value = fields[name]
  if (Array.isArray(value) && value.every((item) => typeof item === "string")) return value
  throw new ArtifactError("invalid", `${name}: must be a list of texts`)
}
