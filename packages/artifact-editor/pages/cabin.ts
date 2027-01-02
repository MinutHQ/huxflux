/** A page as an agent makes one: own styles, a little script, and HTML that isn't tidy. */
export const PAGE = `<!DOCTYPE html>
<html lang=en>
<head>
  <meta charset="utf-8">
  <meta name=viewport content="width=device-width, initial-scale=1">
  <title>The cabin</title>
  <style>
    :root { --ink: #24302b; --pine: #2f5d4a; --paper: #fbfaf5; --line: #d9d6c8 }
    * { box-sizing: border-box }
    body { margin: 0; background: var(--paper); color: var(--ink); font: 17px/1.6 Georgia, serif }
    header { background: var(--pine); color: #fff; padding: 48px 28px 40px }
    header p { margin: 0; opacity: .85; max-width: 34em }
    h1 { font-size: 40px; line-height: 1.1; margin: 0 0 12px }
    nav { display: flex; gap: 18px; padding: 12px 28px; border-bottom: 1px solid var(--line); font: 15px system-ui, sans-serif }
    nav a { color: var(--pine) }
    main { padding: 28px; max-width: 860px; margin: auto }
    .cards { display: grid; grid-template-columns: repeat(auto-fit, minmax(170px, 1fr)); gap: 14px; margin: 24px 0 }
    .card { background: #fff; border: 1px solid var(--line); border-radius: 10px; padding: 16px }
    .card h3 { margin: 0 0 4px; font-size: 19px }
    .card p { margin: 0; font-size: 15px }
    table { border-collapse: collapse; width: 100%; font: 15px system-ui, sans-serif }
    td, th { border-bottom: 1px solid var(--line); padding: 8px 4px; text-align: left }
    figure { margin: 28px 0 }
    figure svg { display: block; width: 100%; height: auto; border-radius: 10px }
    figcaption { font-size: 14px; opacity: .75; margin-top: 6px }
    footer { padding: 20px 28px; border-top: 1px solid var(--line); font-size: 14px }
  </style>
</head>
<body>
  <!-- The colours are those of the door. -->
  <header>
    <h1>The cabin by the lake</h1>
    <p>Yours for two nights in autumn. No road, no neighbours,
       and <em>very</em> dark skies.</p>
  </header>
  <nav><a href="#way">The way</a> <a href="#things">What is there</a> <a href='https://www.openstreetmap.org'>Map</a></nav>
  <main>
    <p>The boat leaves at <b>four</b>. Bring warm socks.</p>

    <div class="cards" id=things>
      <div class=card><h3>Stove</h3><p>Dry wood is behind the door.</div>
      <div class=card><h3>Lamp</h3><p>Oil &amp; matches on the shelf.</div>
      <div class=card><h3>Sauna</h3><p>Takes an hour to get hot.</div>
    </div>

    <figure>
      <svg viewBox="0 0 800 260" role="img" aria-label="A cabin between trees at a lake">
        <rect width="800" height="260" fill="#dfe9e4"/><circle cx="640" cy="70" r="30" fill="#f2c572"/>
        <path d="M0 170L140 60l120 90 110-70 150 100 120-60 160 70v40H0z" fill="#9fbcae"/>
        <rect y="190" width="800" height="70" fill="#5f8f8b"/><path d="M330 190v-50l60-36 60 36v50z" fill="#7a4b32"/>
        <rect x="378" y="150" width="24" height="40" fill="#f2c572"/>
      </svg>
      <figcaption>Seen from the boat.</figcaption>
    </figure>

    <h2 id="way">The way</h2>
    <ul>
      <li>Train to the last stop
      <li>Ten minutes on foot to the jetty
      <li>The boat goes at four, and <strong>only once</strong>
    </ul>

    <TABLE>
      <tr><th>Day<th>Who cooks
      <tr><td>Friday<td>Ada
      <tr><td>Saturday<td>Grace
    </TABLE>
  </main>
  <footer>Last changed <span id=when>today</span>.</footer>
  <script>
    document.getElementById("when").textContent = new Date().toLocaleDateString()
  </script>
</body>
</html>
`

/** The same with its picture in a file of its own. */
export function cabinFiles(round: number): Record<string, string> {
  const [, drawing = ""] = /(<svg.*<\/svg>)/s.exec(PAGE) ?? []
  const picture = drawing.replace("<svg", '<svg xmlns="http://www.w3.org/2000/svg"')
  let page = PAGE.replace(drawing, '<img src="lake.svg" alt="A cabin between trees at a lake" style="width: 100%">')
  if (round > 0) page = page.replace("for two nights", "for three nights").replace("warm socks.", `warm socks. <em>The agent was here ${round}x.</em>`)
  if (round > 0) page = page.replace("    </ul>", "      <li>Bring a torch\n    </ul>")
  return { "index.html": page, "lake.svg": picture }
}
