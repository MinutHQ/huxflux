import { Button, Modal, ModalActions } from "@huxflux/ui"
import { useWhatsNew } from "./hooks/useWhatsNew"
import { WhatsNewItem } from "./components/WhatsNewItem"

const appVersion = import.meta.env.VITE_HUXFLUX_VERSION

/** Shown after an update. Mount once at the app root; it opens itself. */
export function WhatsNewDialog() {
  const { notes, close } = useWhatsNew()
  if (notes.length === 0) return null

  const title = appVersion && !appVersion.includes("dev") ? `What's new in Huxflux ${appVersion}` : "What's new in Huxflux"

  return (
    <Modal onClose={close} title={title} size="xl" className="max-w-2xl max-h-[85vh] flex flex-col">
      <div className="flex-1 min-h-0 overflow-y-auto -mx-5 px-5 flex flex-col gap-6">
        {notes.map((note) => <WhatsNewItem key={note.id} note={note} />)}
      </div>
      <ModalActions>
        <Button size="sm" onClick={close}>Got it</Button>
      </ModalActions>
    </Modal>
  )
}
