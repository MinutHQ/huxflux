import { IconAppWindow, IconFileText, IconMoon, IconSun } from "@tabler/icons-react"

import type { Artifact, Someone } from "./api.ts"
import { timeOf } from "./time.ts"

interface Props {
  artifacts: Artifact[] | null
  people: Someone[]
  me: string
  open: string
  isLost: boolean
  isDark: boolean
  switchDark: () => void
  onOpen: (id: string) => void
  onPerson: (id: string) => void
  onCreate: (kind: string) => void
}

export function KindIcon({ kind, size = 17 }: { kind: string; size?: number }) {
  return kind === "html" ? <IconAppWindow size={size} stroke={1.6} /> : <IconFileText size={size} stroke={1.6} />
}

export function Sidebar({ artifacts, people, me, open, isLost, isDark, switchDark, onOpen, onPerson, onCreate }: Props) {
  return (
    <aside className="sidebar">
      <header>
        <h1>Artifacts</h1>
        <button className="icon" onClick={switchDark} aria-label={isDark ? "Light colours" : "Dark colours"} title={isDark ? "Light colours" : "Dark colours"}>
          {isDark ? <IconSun size={17} stroke={1.6} /> : <IconMoon size={17} stroke={1.6} />}
        </button>
      </header>
      <div className="create">
        <button onClick={() => onCreate("markdown")}>
          <IconFileText size={16} stroke={1.6} /> Document
        </button>
        <button onClick={() => onCreate("html")}>
          <IconAppWindow size={16} stroke={1.6} /> Page
        </button>
      </div>
      <nav aria-label="Artifacts">
        {artifacts?.map((one) => (
          <button key={one.id} className="row" aria-current={one.id === open ? "page" : undefined} onClick={() => onOpen(one.id)}>
            <KindIcon kind={one.kind} />
            <span className="words">
              <span className="title">{one.title}</span>
              <span className="quiet">
                {one.updatedBy} · {timeOf(one.updatedAt)}
              </span>
            </span>
          </button>
        ))}
      </nav>
      {isLost && <p className="lost" role="status">The server doesn't answer. Trying again.</p>}
      <footer>
        <label>
          You are
          <select value={me} onChange={(event) => onPerson(event.target.value)}>
            {people.map(({ id, name }) => (
              <option key={id} value={id}>{name}</option>
            ))}
          </select>
        </label>
      </footer>
    </aside>
  )
}
