import { IconSparkles, IconUser } from "@tabler/icons-react"
import { useEffect, useState } from "react"

import { loadVersions, restoreVersion, type Artifact, type Version } from "./api.ts"
import { timeOf } from "./time.ts"

interface Props {
  artifact: Artifact
  me: string
  /** The newest one that the editor knows. */
  version: string | number
  onChanged: () => void
}

export function History({ artifact, me, version, onChanged }: Props) {
  const [versions, setVersions] = useState<Version[] | null>(null)
  const [problem, setProblem] = useState<string | null>(null)
  const [restoring, setRestoring] = useState<number | null>(null)
  useEffect(() => {
    let isOver = false
    loadVersions(me, artifact.id).then(
      (loaded) => isOver || setVersions(loaded),
      (error: Error) => isOver || setProblem(error.message),
    )
    return () => void (isOver = true)
  }, [artifact.id, me, version])

  const restore = async (id: string, number: number) => {
    setRestoring(number)
    setProblem(null)
    await restoreVersion(me, artifact.id, id).then(onChanged, (error: Error) => setProblem(error.message))
    setRestoring(null)
  }
  return (
    <aside className="panel" aria-label="Versions">
      <h3>Versions</h3>
      {problem && <p className="hint warn" role="alert">{problem}</p>}
      <ol className="versions">
        {versions?.map(({ id, by, isAgent, createdAt }, at) => {
          const number = versions.length - at
          return (
            <li key={number}>
              {isAgent ? <IconSparkles size={16} stroke={1.6} /> : <IconUser size={16} stroke={1.6} />}
              <span className="words">
                <span className="title">Version {number}</span>
                <span className="quiet">{by} · {timeOf(createdAt)}</span>
              </span>
              {at === 0 ? <span className="tag">Now</span> : <button disabled={restoring !== null} onClick={() => void restore(id, number)}>{restoring === number ? "Going back" : "Go back"}</button>}
            </li>
          )
        })}
      </ol>
      <p className="hint">A new version is saved 8 seconds after the last change. Going back makes a new one too.</p>
    </aside>
  )
}
