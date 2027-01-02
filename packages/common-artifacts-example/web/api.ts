import type { DraftStorage, EditingAddress } from "@common-artifacts/editor"

export interface Artifact {
  id: string
  title: string
  kind: string
  version: string
  updatedAt: string
  updatedBy: string
}

export interface Version {
  id: string
  by: string
  isAgent: boolean
  createdAt: string
}

export interface Someone {
  id: string
  name: string
}

async function ask<T>(me: string, path: string, body?: unknown): Promise<T> {
  const headers = { "x-person": me, "content-type": "application/json" }
  const answer = await fetch(`/api/${path}`, body === undefined ? { headers } : { method: "POST", headers, body: JSON.stringify(body) })
  if (answer.status === 204) return undefined as T
  const content = (await answer.json()) as T & { error?: { message: string } }
  if (!answer.ok) throw new Error(content.error?.message ?? "The server doesn't answer.")
  return content
}

export const loadPeople = () => ask<Someone[]>("", "people")
export const loadArtifacts = (me: string) => ask<Artifact[]>(me, "artifacts")
export const loadVersions = (me: string, id: string) => ask<Version[]>(me, `artifacts/${id}/versions`)
export const createArtifact = (me: string, kind: string) => ask<Artifact>(me, "artifacts", { kind })
export const askAgent = (me: string, id: string) => ask<void>(me, `artifacts/${id}/agent`, {})
export const restoreVersion = (me: string, id: string, version: string) =>
  ask<void>(me, `artifacts/${id}/versions/${version}/restore`, {})

/** `lost` gets words that were kept here and can't be sent any more. */
export function connectionTo(id: string, me: string, device: string, lost?: (words: string) => void): EditingAddress {
  const url = `/api/artifacts/${encodeURIComponent(id)}/editing`
  return { url, headers: { "x-person": me, "x-device": device }, storage: storageOf(me), ...(lost && { lost }) }
}

/** Two people can use the same browser here, and nobody can send what somebody else wrote. */
function storageOf(me: string): DraftStorage {
  const nameOf = (name: string) => `${me} ${name}`
  return {
    getItem: (name) => localStorage.getItem(nameOf(name)),
    setItem: (name, value) => localStorage.setItem(nameOf(name), value),
    removeItem: (name) => localStorage.removeItem(nameOf(name)),
  }
}
