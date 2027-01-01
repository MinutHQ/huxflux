# previews

Shows the user in a browser what a server in a workspace serves. A page that an agent wrote can do anything, so it is treated like a stranger's.

With [Use as localhost](#use-as-localhost), a device of the user has the ports of a workspace at the same numbers, and nothing is changed or kept out.

**Owns:** no data. What is open is only in memory, so a restart of the hub closes it.

**Public surface**

| Item | What it does |
|---|---|
| `Previews` | Those that are open. The hub gives it to the `routes` as an `Extension`. |
| `PreviewsService` | Closes them when a workspace goes away or an app is removed |
| `Servers`, `OnMachines` | The way to a server, through the connection that its machine has to the hub |
| `routes` | The endpoints below, only for the user's apps |

| Endpoint | What it does |
|---|---|
| `POST /v1/previews` | Opens a `port` of a `process` from [`GET /v1/processes`](../workbench/README.md#what-runs), and returns a `link` that works once, for two minutes. The same port again gives another link to the same preview. |
| `GET /v1/previews` | Those that are open |
| `POST /v1/previews/{id}/links` | A link for one more browser |
| `POST /v1/previews/{id}/connections` | Carries one connection of a browser to a preview with the reach `device`. Only for the app that opened it, over HTTP/2. |
| `DELETE /v1/previews/{id}` | Closes it for everybody. The server goes on. |
| `POST /v1/localhost` | Turns on [Use as localhost](#use-as-localhost) for a `workspace` on the caller's device, as long as it reads the answer |
| `GET /v1/localhost` | The devices that have it on now |
| `DELETE /v1/localhost/{id}` | Ends it, on whichever device |
| `POST`, `GET /v1/localhost/{id}/ports/{port}/connections` | Carries one connection, over HTTP/2 or as a WebSocket. Only for the app that turned it on. |

**Events:** `preview.opened`, `preview.closed`, `localhost.opened`, `localhost.closed`. They never have a link. After a restart of the hub nothing says so: load the list again.

## What keeps others out

- **Every preview has a listener of its own.** With `"reach": "this_computer"`, which is the default, it is at `http://p<random>.localhost:<port>` and only on this computer. The random name matters: browsers send cookies to every port of a name.
- **With `"reach": "network"`** it listens at one address of the hub's computer in a private network, and never at a public one. No later preview gets the same port until the hub restarts. There is no encryption, so others in that network could read along.
- **With `"reach": "device"`** the hub listens nowhere. The app does, at a port of its own device, and carries each connection here through its [encrypted connection](../remote/README.md). Only the app that opened the preview can do that, and it ends with the app's access. All rules below are checked here, by the same code.
- **The link sets a cookie** that scripts can't read and other websites can't send. It belongs to the app that asked for the link, and stops working when that app is removed.
- **A request needs the exact address in `Host`,** so another name that leads here (DNS rebinding) shows nothing. It also has to come from the preview's own page, or from the user who goes there. `Sec-Fetch-Site`, `Origin` and `Referer` say which.
- **Nobody can put it into another page,** also not our apps.
- **The page can load only from itself and from `https:` addresses.** So it can't call the hub or another service of the user over `http:`. An app whose page calls a second local port needs the proxy of its development server for that, or [Use as localhost](#use-as-localhost).
- **Whose server answers is checked by the machine, for every new connection.** With limits, the way leads into the restricted process of that agent or terminal, where nobody else can listen. Without, the system must say that all who could answer at the port were started by the same agent or terminal, before and after connecting. Otherwise it is `server_not_found`. An agent without limits can name another one as its own starter, as in [processes](../processes#whose-is-it).

## What changes on the way

- The server sees `Host`, `Origin` and `Referer` as if the browser was at `localhost`, because Vite and others refuse other names. It never sees our cookie, tokens of the hub or where the browser is.
- In texts, redirects and cookies, `http`, `https`, `ws` and `wss` addresses at `localhost` with the server's own port become the preview's. Other ports stay, and so do encoded addresses such as in a `redirect_uri`.
- A server with HTTPS is recognised, and its own certificate is accepted.
- Answers pass as they come, so live reload, streams and big files work. While nothing answers, a page says so and tries again every two seconds.

## Where it works

For agents without limits, with limits, in Docker and on other machines, because every connection goes through the runner. A cloud sandbox works the same way and doesn't pause while the server listens, but nobody has tried it with a real one.

On a Mac too, where the system says who listens. Only agents without limits and terminals have servers there, because a Mac doesn't let a limited agent listen at any port. Not on Windows yet, where [processes](../processes) can't say who listens.

## For the desktop and phone apps

- **Open the link in the system's browser, or in a window that shares nothing with the app.** Never in a frame, which stays empty, and never in a view that can call into the app.
- **Ask for a new link each time,** right before you open it. Don't keep, log or share one.
- **On the hub's computer** use `this_computer`. Safari may not know names that end in `.localhost`. If it doesn't open, use another browser.
- **On another device** use `network`, and give as `address` the one where the app itself reaches the hub, if that is an IP address. Say before that others in this network could read along. To open one on a phone from the desktop, show the link as a QR code.
- **Away from home** use `device`. [`viewer`](../viewer/README.md) does everything for that, and is for the apps' SDK. A web page can't, because it can't open a port.
- **Offer it, don't do it:** `ports` of a process say what can be opened. Nothing opens by itself.
- The codes that a button can explain are `server_not_found`, `machine_not_connected`, `sandbox_waking`, `no_private_address`, `not_a_private_address`, `too_many_previews` and `preview_not_found`.

## Use as localhost

A preview has an address of its own, which breaks an app that has fixed ones: a list for CORS, a redirect after signing in, or a page that calls an API at a second port. With this, `localhost:3000` on the user's device leads to port 3000 of the workspace, and all its other ports work at the same time.

- **Off until the user turns it on,** for one workspace and one device. An agent can't: its token opens none of these endpoints.
- **Bytes pass as they are.** Nothing reads or changes them, so WebSockets, HTTPS, HTTP/2 and databases work. There is no page of ours either: a connection that fails is reset.
- **The answer to `POST /v1/localhost` is a stream.** `on` has the `id`, `ports` has what is open at the start and after each change, and `off` is the end with a `reason`: `closed`, `replaced` or `workspace_gone`. Without `off`, only the connection was lost: ask again. A comment comes every ten seconds.
- **It ends with that stream,** and all connections with it. So nothing stays open when the app, the device or its access is gone.
- **Who answers is checked as for previews,** by the machine and for each connection. Only programs that were started in this workspace can: another service of the machine, or another worker, is `server_not_found`. An agent with limits has a `localhost` of its own, and the way leads in there.
- **On the same computer,** programs without limits are at `localhost` already. To find that out, `on` has a `place`: an app that reads this `word` at this port of its own `127.0.0.1` is on the same computer, in the same network. It then needs to forward only ports whose `reach` is `closed`.
- **At most** 100 connections for each, and 32 that are on at once.

**What is lost compared with a preview.** This is what every local development server has, and the app should say it before the user turns it on:

- Any program on the device can connect, without a link or cookie. So can any website in the user's browser, as far as the server's own rules for CORS allow it, or with another name that leads to `127.0.0.1`.
- Browsers send the cookies of `localhost` to all its ports. The agent's server sees those of the user's other local apps, and can set some for them.
- What a page saved at `http://localhost:3000` stays there, also a service worker. The next app at this port gets it, and the other way round.
- Other local programs that trust `http://localhost:3000` trust the agent's page then.
- With all ports of a workspace, the agent decides which ports open on the device, and can look there like another local program. It never gets a port that one has.

A browser profile only for this keeps the cookies and storage apart.

## What stays open

- In the network, all previews have the same IP address, so browsers share the cookies that the *servers* set between them. Ours can't be used by another one, but a page can read what another server left for scripts.
- Without encryption, browsers don't say where a request comes from. Then a missing `Referer` is refused unless a page is wanted, so another preview at that address can send the user to a page but not read it.
- The page can reach `https:` services in the user's network whose certificate the browser trusts, and send the user to any address.
