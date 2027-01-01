# Linked Agents, version 1 (draft for comments)

How a person links an agent system with their own hub by signing in once, so that the bots of the system and the agents of the hub can work together. This is what each side has to do. Why it is made this way is in the [plan](../../plans/011-linked-systems-and-bots.md).

**For any system.** Messages are plain [A2A 1.0](https://a2a-protocol.org). This adds who wrote a message, who it is for, and how both sides get to know each other. The names aren't final. **Must** marks what the other side relies on.

```
 system ◀── the person signs in (OAuth 2.1) ── hub
   1. the hub asks who the person is and which bots there are
   2. the person agrees to both directions
   3. the hub sends a key for each chosen bot, and its address
 bots   ◀─────────── messages, over A2A ──────────▶  hub
```

## 1. What the system offers

| Request | Answer |
|---|---|
| `GET /.well-known/linked-agents` | `{"versions": [1], "name": "Northwind", "api": "/linked-agents/v1/"}`, without a token |
| `GET {api}/me` | `{"id": "u-17", "name": "Robin"}`, who signed in |
| `GET {api}/agents` | The bots that may work for this person |
| `PUT {api}/link` | Takes what the hub says about itself, answers `204` |
| `DELETE {api}/link` | The hub ends the link, answers `204` |

- `api` and the address of each bot **must** be on the same server as the well-known address: the same scheme, name and port. The hub sends its token nowhere else, and leaves out bots elsewhere.
- Everything but the first needs the token of the person. Without one, the answer **must** be `401`.

### Signing in

OAuth 2.1 with PKCE (`S256`), as the Model Context Protocol does it: the `401` of `{api}/me` or `/.well-known/oauth-protected-resource` leads to the authorization server. It **must** know clients by a [client ID metadata document](./client.json), and **must** give a refresh token. The scope is `agents:link`.

- **The token is for this person only,** never for the whole system. What they may do there is decided there, with each request.
- **A refresh token that is refused ends the link.** Answer `429` or `5xx` for a problem that passes.

### Bots

```json
{ "agents": [{
  "id": "planner",
  "card": {
    "name": "Planner", "description": "Looks after plans", "iconUrl": "https://…/planner.png",
    "supportedInterfaces": [
      { "url": "https://agents.example.com/bots/planner", "protocolBinding": "HTTP+JSON", "protocolVersion": "1.0" }
    ]
  },
  "people": [{ "id": "u-23", "name": "Kim" }]
}] }
```

- `id` has 1 to 200 letters, without spaces, and always stays with the same bot.
- `card` is an A2A agent card. The hub needs only these fields.
- `people` is optional: who else can use this bot. The user of the hub can choose whose words it may bring.
- **The system vouches for its bots.** The hub reads the list about once an hour. A bot that isn't in it any more loses its key. A new one is offered to the user, and isn't let in by itself.
- The hub loads `iconUrl` once, without the token. PNG, JPEG, GIF and WebP up to 1 MB are shown.

### What the hub says

```json
{ "address": "https://hub.example.com/a2a", "agents": [{ "id": "planner", "key": "…" }] }
```

- It replaces what the hub said before. A bot that isn't in `agents` may not work there any more.
- `key` is there only once, when it is new. Keep it until the next one or the end. It proves which bot writes, so the bots **must not** share it.
- `address` is `null` while the hub can't be reached from outside. It can still write to the bots.

## 2. Messages

Both directions are A2A 1.0 over `HTTP+JSON`. The hub sends its token to a bot, and a bot sends its key to the hub. Each message has this in `metadata`, and the request says `A2A-Extensions: https://huxflux.dev/linked-agents/v1`:

```json
{ "https://huxflux.dev/linked-agents/v1": {
  "from": { "kind": "person", "id": "u-17", "name": "Robin" },
  "for": { "id": "u-17", "name": "Robin" },
  "tags": [{ "kind": "user" }]
} }
```

| Field | Meaning |
|---|---|
| `from` | Who wrote these words: `{"kind": "person", "id", "name"}`, or `{"kind": "agent", "name"}` for an agent's own words |
| `for` | The person for whom an agent writes. Required if `from` is an agent. |
| `tags` | Who it is for: `{"kind": "worker"}` or `{"kind": "user"}`, the user of the hub. Without tags, it is for whoever works on the task. |

- **A message to a hub must say who wrote it,** or it is refused. The system has to check who that is, because the hub can't.
- **Someone else's words are never given as the person's own.** If a bot passes on what Kim wrote, `from` is Kim.
- A bot answers with a message, or with a task that the hub follows. `TASK_STATE_INPUT_REQUIRED` is an answer too, and the next message goes on with that task.
- `messageId` is the same if a message is sent again. Carry it out once.

## 3. The end

Either side can end it, and then both directions have ended.

| Who | How |
|---|---|
| The hub | It deletes the keys, calls `DELETE {api}/link`, and revokes its token if the server can do that |
| The system | `DELETE {address}/link` with the key of any bot. Or it ends the sign-in, which the hub notices within an hour or two |
