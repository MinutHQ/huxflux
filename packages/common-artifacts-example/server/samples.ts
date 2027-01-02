/** What is there at the start, and what new artifacts begin with. */

export interface Sample {
  title: string
  text: string
  files: Record<string, string>
}

const LAKE = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 800 260" role="img" aria-label="A cabin between trees at a lake">
  <rect width="800" height="260" fill="#dfe9e4"/><circle cx="640" cy="70" r="30" fill="#f2c572"/>
  <path d="M0 170L140 60l120 90 110-70 150 100 120-60 160 70v40H0z" fill="#9fbcae"/>
  <rect y="190" width="800" height="70" fill="#5f8f8b"/><path d="M330 190v-50l60-36 60 36v50z" fill="#7a4b32"/>
  <rect x="378" y="150" width="24" height="40" fill="#f2c572"/>
</svg>
`

const CABIN = `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>The cabin by the lake</title>
  <style>
    :root { --ink: #24302b; --pine: #2f5d4a; --paper: #fbfaf5; --line: #d9d6c8 }
    * { box-sizing: border-box }
    body { margin: 0; background: var(--paper); color: var(--ink); font: 17px/1.6 Georgia, serif }
    header { background: var(--pine); color: #fff; padding: 56px 32px 48px }
    header > * { max-width: 800px; margin-inline: auto }
    header p { margin-block: 0; opacity: .88; font-size: 19px }
    h1 { font-size: 44px; line-height: 1.1; margin-block: 0 12px; letter-spacing: -.01em }
    main { max-width: 864px; margin: auto; padding: 32px }
    img { display: block; width: 100%; border-radius: 12px }
    .cards { display: grid; grid-template-columns: repeat(auto-fit, minmax(190px, 1fr)); gap: 16px; margin: 28px 0 }
    .card { background: #fff; border: 1px solid var(--line); border-radius: 12px; padding: 18px }
    .card h3 { margin: 0 0 4px; font-size: 19px }
    .card p { margin: 0; font-size: 15px }
    a { color: var(--pine) }
  </style>
</head>
<body>
  <header>
    <h1>The cabin by the lake</h1>
    <p>Yours for two nights in autumn. No road, no neighbours, and <em>very</em> dark skies.</p>
  </header>
  <main>
    <img src="lake.svg" alt="A cabin between trees at a lake">
    <div class="cards">
      <div class="card"><h3>Stove</h3><p>Dry wood is behind the door.</p></div>
      <div class="card"><h3>Lamp</h3><p>Oil and matches on the shelf.</p></div>
      <div class="card"><h3>Sauna</h3><p>Takes an hour to get hot.</p></div>
    </div>
    <h2>The way</h2>
    <p>The boat leaves at <b>four</b>, and only once. Bring warm socks.</p>
    <ul>
      <li>Train to the last stop</li>
      <li>Ten minutes on foot to the jetty</li>
      <li>Half an hour on the boat</li>
    </ul>
  </main>
</body>
</html>
`

const TRIP = `# Autumn trip

We leave on **Friday** and come back on Sunday.

## What to bring

- [x] Tent
- [ ] Sleeping bags
- [ ] A warm jumper, because the nights are *cold*

## The way

1. Train to the last stop
2. Ten minutes on foot to the jetty
3. The boat at four, see [the map](https://www.openstreetmap.org)

> The boat goes only once a day.

| Day | Who cooks |
| --- | --- |
| Friday | Ada |
| Saturday | Grace |
`

const NOTES = `# Notes from Monday

**Decided**

- Everybody writes in the same document
- Agents publish a version, and it is merged into what people write

**Open**

- [ ] Which colours do pages start with?
- [ ] Who can see a page outside the team?
`

export const AT_FIRST: Sample[] = [
  { title: "Notes from Monday", text: "What was decided, and what is open.", files: { "notes.md": NOTES } },
  { title: "Autumn trip", text: "When we leave, what to bring, and who cooks.", files: { "trip.md": TRIP } },
  { title: "The cabin by the lake", text: "A page about the cabin.", files: { "index.html": CABIN, "lake.svg": LAKE } },
]

const PAGE = CABIN.replace(/<header>[\s\S]*<\/main>/, "<header>\n    <h1>New page</h1>\n    <p>One sentence about it.</p>\n  </header>\n  <main>\n    <h2>First part</h2>\n    <p>Click here and write.</p>\n  </main>")
  .replace("The cabin by the lake", "New page")

export const NEW: Record<string, Sample> = {
  markdown: { title: "New document", text: "A document.", files: { "document.md": "# New document\n\nClick here and write.\n" } },
  html: { title: "New page", text: "A page.", files: { "index.html": PAGE } },
}
