import { useCallback, useEffect, useState } from "react"
import { selectUnseenNotes, sortNewestFirst, type WhatsNewNote } from "@huxflux/shared"
import { releaseNotes } from "../releaseNotes"

const SEEN_KEY = "huxflux:whats-new-seen"
const OPEN_EVENT = "huxflux:open-whats-new"
const RECENT_LIMIT = 10

function readSeenIds(): string[] | null {
  const raw = localStorage.getItem(SEEN_KEY)
  if (raw === null) return null
  try {
    const parsed: unknown = JSON.parse(raw)
    return Array.isArray(parsed) ? parsed.filter((id): id is string => typeof id === "string") : []
  } catch {
    return []
  }
}

interface WhatsNewState {
  notes: WhatsNewNote[]
  close: () => void
}

/**
 * Opens the dialog with unseen notes on load, and with the most recent notes
 * when something dispatches the `huxflux:open-whats-new` window event.
 * Notes count as seen as soon as they are shown.
 */
export function useWhatsNew(): WhatsNewState {
  const [initial] = useState(() => selectUnseenNotes(releaseNotes, readSeenIds()))
  const [notes, setNotes] = useState<WhatsNewNote[]>(initial.unseen)

  useEffect(() => {
    localStorage.setItem(SEEN_KEY, JSON.stringify(initial.seenIds))
  }, [initial])

  useEffect(() => {
    function onOpen() { setNotes(sortNewestFirst(releaseNotes).slice(0, RECENT_LIMIT)) }
    window.addEventListener(OPEN_EVENT, onOpen)
    return () => window.removeEventListener(OPEN_EVENT, onOpen)
  }, [])

  const close = useCallback(() => setNotes([]), [])
  return { notes, close }
}
