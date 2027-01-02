import { useCallback, useEffect, useState } from "react"

import { createArtifact, loadArtifacts, loadPeople, type Artifact, type Someone } from "./api.ts"
import { ArtifactScreen } from "./ArtifactScreen.tsx"
import { Sidebar } from "./Sidebar.tsx"

const POLL_MS = 2500
const given = () => new URLSearchParams(location.hash.slice(1))

/** Who, and which artifact, are in the address, so that two windows can be two people. */
function usePlace() {
  const [place, setPlace] = useState(given)
  useEffect(() => {
    const hear = () => setPlace(given())
    addEventListener("hashchange", hear)
    return () => removeEventListener("hashchange", hear)
  }, [])
  const go = useCallback((change: Record<string, string>) => {
    location.hash = new URLSearchParams({ ...Object.fromEntries(given()), ...change }).toString()
  }, [])
  return { me: place.get("as") ?? "ada", open: place.get("open") ?? "", go }
}

function useDark() {
  const [isDark, setDark] = useState(() => matchMedia("(prefers-color-scheme: dark)").matches)
  useEffect(() => {
    const dark = matchMedia("(prefers-color-scheme: dark)")
    const hear = () => setDark(dark.matches)
    dark.addEventListener("change", hear)
    return () => dark.removeEventListener("change", hear)
  }, [])
  useEffect(() => void (document.documentElement.dataset.theme = isDark ? "dark" : "light"), [isDark])
  return [isDark, () => setDark((was) => !was)] as const
}

export function App() {
  const { me, open, go } = usePlace()
  const [isDark, switchDark] = useDark()
  const [people, setPeople] = useState<Someone[]>([])
  const [artifacts, setArtifacts] = useState<Artifact[] | null>(null)
  const [isLost, setLost] = useState(false)

  const load = useCallback(async () => {
    try {
      setArtifacts(await loadArtifacts(me))
      setLost(false)
    } catch {
      setLost(true)
    }
  }, [me])
  useEffect(() => void loadPeople().then(setPeople, () => setLost(true)), [])
  useEffect(() => {
    void load()
    const timer = setInterval(() => document.hidden || void load(), POLL_MS)
    return () => clearInterval(timer)
  }, [load])

  const shown = artifacts?.find((one) => one.id === open)
  const create = async (kind: string) => {
    const { id } = await createArtifact(me, kind)
    await load()
    go({ open: id })
  }
  return (
    <div className="app" data-open={shown !== undefined}>
      <Sidebar
        {...{ artifacts, people, me, isLost, isDark, switchDark }}
        open={open}
        onOpen={(id) => go({ open: id })}
        onPerson={(id) => go({ as: id })}
        onCreate={(kind) => void create(kind).catch(() => setLost(true))}
      />
      {shown ? (
        <ArtifactScreen key={`${shown.id} ${me}`} artifact={shown} me={me} isDark={isDark} onBack={() => go({ open: "" })} onChanged={load} />
      ) : (
        <main className="empty">
          <p>{open && artifacts ? "This artifact isn't here any more." : "Choose an artifact, or make a new one."}</p>
        </main>
      )}
    </div>
  )
}
