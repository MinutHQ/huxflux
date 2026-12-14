import type { WhatsNewNote } from "@huxflux/shared"

function formatDate(date: string): string {
  const parsed = new Date(`${date}T00:00:00`)
  if (Number.isNaN(parsed.getTime())) return date
  return parsed.toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" })
}

export function WhatsNewItem({ note }: { note: WhatsNewNote }) {
  return (
    <article className="flex flex-col gap-2">
      <div className="flex items-baseline justify-between gap-3">
        <h3 className="text-[13px] font-medium text-foreground">{note.title}</h3>
        <time dateTime={note.date} className="shrink-0 text-[11px] text-muted-foreground">{formatDate(note.date)}</time>
      </div>
      <p className="text-[12px] leading-relaxed text-muted-foreground">{note.body}</p>
      {note.screenshot && (
        <img
          src={note.screenshot.src}
          alt={note.screenshot.alt}
          loading="lazy"
          className="w-full rounded-lg border border-border"
        />
      )}
    </article>
  )
}
