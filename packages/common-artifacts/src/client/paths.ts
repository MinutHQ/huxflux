import { ArtifactError } from "../errors.ts"
import { isId } from "./untrusted.ts"

/** A part of an address with an ID, which can't lead anywhere else. */
export function pathOf(place: string, id: string): string {
  if (!isId(id)) throw new ArtifactError("not_found", "There is nothing with this ID.")
  return `${place}/${encodeURIComponent(id)}`
}
