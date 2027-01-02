# exchange

Artifacts that this hub exchanges with other systems over [Common Artifacts](../commonartifacts/SPEC.md). It is the home of its own artifacts there, and a client for artifacts whose home is another server.

**Owns:** the servers that the user connected, with their tokens, which artifact here is which one there, and versions on their way. Tables start with `exchange`. Artifacts and comments belong to [`artifacts`](../artifacts), and content to [`files`](../files).

**Public surface**

| Item | What it does |
|---|---|
| `home_routes` | The protocol's API, for other systems of the user |
| `Exchange` | Everything that asks other servers |
| `routes` | `/v1/artifact-servers`, `/v1/artifacts/{id}/home` and `/v1/artifacts/{id}/data`, for the user's apps |
| `ask_home_first` | Around the routes of `artifacts`: asks the home before something is shown |
| `tools`, `with_homes` | `push_artifact` and `artifact_data` for agents, and the same question before they read |
| `ExchangeService` | Sends what agents push |

Events: `artifact_server.connected` and `disconnected` about `artifact-server:{id}`, and `artifact.push_planned` and `pushed` about `artifact:{id}`.

## This hub as a home

- `/.well-known/common-artifacts` describes it, and the API is at `/common-artifacts/v1`. Each request has a key that the user made for the other system (`/v1/artifact-keys`, in [`access`](../access)). It opens nothing else of the hub.
- **Nobody hears anything without a valid token,** not even that an address doesn't exist. `sign_in` is around the whole API, and `in_form` gives every error the form of the protocol.
- **A key reaches what the user chose:** everything, one project, or single artifacts, with the rights `read`, `use`, `comment` and `write`. An artifact can allow less, never more. The rest looks as if it didn't exist, also in lists, spaces, deleted artifacts and questions about files.
- **Taking a key back ends open requests,** and a file that is still being sent ends with an error.
- An app of this hub gets in too, as the user.
- **The user and their agents get different answers.** Agents elsewhere see only what their own system pushed, until the user decides for an artifact (`PUT /v1/artifacts/{id}/agents`). Whoever doesn't say for whom they ask counts as an agent.
- Files are only sent as downloads that can't run. Pages are shown with a view address, as before.
- **Waiting for changes costs no questions to the database.** Requests wait for an event about their artifact, and then look once. They end after 50 seconds, and when the key is taken back.
- An app of this hub uses this API for comments on artifacts that have their home here.

## This hub as a client

| Step | What happens |
|---|---|
| **Connect** | With a pasted token, or by signing in. The hub asks `/me` and shows as whom. |
| **Show** | `POST /v1/artifact-servers/{id}/artifacts` makes a copy here. Each time it is shown, its home is asked first. |
| **Push** | `POST /v1/artifacts/{id}/home`. The same key is used until the answer is known, so a lost answer never makes two. |
| **Save** | `POST /v1/artifacts/{id}/data` passes on what a page asks, to this hub or to the home elsewhere, with the access that the user has there. Agents use `artifact_data`. Nothing is kept here. |
| **Comment** | Under `/v1/artifacts/{id}/home/…`. The hub only passes it on, and keeps nothing. |

## Rules

- **Tokens never leave this crate,** except to the server that they are for. They are encrypted in the database, and in no answer, event, log, page or tool.
- **An address is someone else's input.** Private networks are refused when it is entered and again when its name is looked up. `localhost` works only if the user entered it. Redirects aren't followed, except one for a file, which goes without the token. No proxy is used, because a proxy would look up names without these checks.
- **Everything that arrives is checked by its hash** before anything is saved.
- **An agent gets something made elsewhere only if its home allows agents and the user gave it to them.** The home is asked once for the person and once for the agent, and only the second answer counts for agents. If the home has a newer version that agents can't see, they see none.
- **Access that is gone** deletes the copy at once, and what was made here stays. A home that can't be reached deletes nothing.
- **An agent's push asks the user,** with the files and the place. An agent can't push what came from elsewhere.
- **A page can flood its home,** so an artifact can send 200 changes at once, and then five a second.
- **The hub doesn't know whether the user was asked** before a page saved something. The app is responsible, see the [guide](../hub/GUIDE.md#pages-that-save-something).
- **What an agent saves elsewhere is sent before its token is checked the last time,** because nothing can be sent while the database is changed. If it ends in that moment, the record stays there.
- **If both sides have a new version, nothing is replaced.** The user takes theirs, or makes a copy and pushes that.

## Signing in

OAuth 2.1 with PKCE, as MCP does it. The app listens at `http://127.0.0.1:{port}/artifact-servers`, opens the address that the hub gives it, and passes back what the browser brings. The server knows this client by [`client.json`](./client.json), **which has to be published at the address that it names.** A server that only signs in apps it knows takes a token instead. If that page is missing, starting a sign-in says so and suggests a token.

## Not here yet

Other systems reach this API at home or through the user's own network, not through the relay. Links for publishing.
