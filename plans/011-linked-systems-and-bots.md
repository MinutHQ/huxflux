# Linked systems and bots in chats

Another agent system can have many people with roles, and bots that work for them, such as one that looks after a person's email and tasks. Its user also uses Huxflux. **Agreed and built, see [Built so far](#built-so-far).** Without a link, such a system can give work to a hub over MCP and A2A with a key. It shows up under the name of the key.

## Linking a person

The user signs in to the other system once, from Huxflux. This link says: *this hub belongs to this person over there*. Everything else follows from it.

```
 Huxflux hub (one user)  ◀── linked by signing in ──▶  that person's account
   shows their artifacts ───────────────────────────▶  roles decide what it returns
   workers and chats     ◀───────────────────────────  that person's bots
```

- **OAuth 2.1, as for MCP.** The hub acts for this person only, never for the whole system.
- **The same step gives the other system its key for the hub,** so the user doesn't have to copy one. The user sees both directions before agreeing: what Huxflux may see there, and what the bots may do here.
- **Roles stay in the other system.** It answers each request with what this person may do now. If a role changes there, the next request already follows it. Huxflux has no copy of roles or groups.
- **Artifacts use the same link,** see [Common Artifacts](../crates/commonartifacts/SPEC.md#3-access).
- **Either side can end it,** and both directions end at once.

## Bots

A link can have several bots. Each is a participant with its own name and picture, not one key for all.

| What | How |
|---|---|
| **Who it is** | Its A2A agent card: `name`, `description`, `iconUrl`, and the address to reach it |
| **Who wrote a message** | A small A2A extension: the ID of the bot, and the person it acts for |
| **What it may do** | The rights that outside agents already have, set for each bot: repositories, machines, projects, answers |

- **The other system vouches for its bots.** The hub accepts a bot only if the link's system lists it.
- **A bot can't look like the user, a worker or Huxflux.** Apps always show that it is a bot, and from which system.
- **The hub gets the picture once, checks it and keeps it.** Apps never load it from the other system, which would tell it when and where someone looks.

## In a chat

- **A bot writes under its own name:** it starts a worker, adds to the work, or asks the worker something it can't answer itself.
- **Tagging decides who a message is for.**

| Message | Goes to |
|---|---|
| Without a tag | The worker, as today |
| `@bot` | That bot, over A2A. Its answer appears in the chat. |
| `@you`, by a bot or worker | The user: in "Needs you", with a notification |
| `@worker` and `@bot` | Both |

- **A tag is saved as an ID,** not as text, so two bots with the same name are never confused.
- **A bot sees what it wrote, what it is tagged in, and the results of its own work.** It doesn't get the rest of the chat unless the user shares it.
- **The worker isn't told about messages for others.** This saves tokens. Tag it too if it should know.
- **A question from a worker goes to the bot that gave the work, if the user allows this bot to answer.** If the bot doesn't know, it tags the user. Permissions always go to the user, unless the user has allowed this bot to give them.
- **What a bot writes is never the user's word.** The worker is told who wrote it.
- **No endless talks.** After ten messages between a bot and a worker without the user or finished work, the hub stops and asks the user.
- **The user can mute a bot** in one chat or everywhere. It can't write then, and work that it started goes on.

## Bots that several people use

A bot can be shared in its own system. The user decides for each bot whose words it may bring to this hub:

| Choice | Who can write through it |
|---|---|
| **Only me** (default) | The linked person |
| **People I choose** | Those people as well |
| **Everyone with access to the bot** | Whoever its own system lets use it, also people added later |

- **The user takes the risk, and is told so before allowing it:** these people can have workers run code on the user's machines, use up the user's subscription, and read what the workers answer. The hub shows what the bot may do in the same place.
- **The bot's rights are the limit for all of them.** A user who shares a bot can give it fewer rights, such as one repository in a sandbox.
- **Others stay guests.** They have no account here and see only what the bot sees. The chat shows their name and the bot: "Kim, through Helper".
- **Their words are never the user's.** They can't approve anything, change settings or invite others. A bot that may answer for the user does this only for the linked person.
- **The other system says who wrote.** The hub can't check this itself, and refuses a message that doesn't say it.
- **The user can remove a person or the whole bot at any time,** which counts at once.

## What is needed

1. Bots as participants, and an author for each message in the API.
2. Tags in the API, and routing by tag.
3. The hub as a client of A2A, to reach a bot. Today it only answers calls. The hub starts the connection, so it works on a laptop. To be reached while it runs, it has its own address at the relay.
4. Linking by signing in.

The extension for the sender and tags is written down like Common Artifacts, so any agent system can use it.

## Built so far

- **Linking by signing in once.** The user signs in over OAuth 2.1, sees both directions, and chooses the bots and their rights. The other system then gets a key for each bot and the address of the hub. Either side can end it, and both directions end at once.
- **The hub as a client of A2A.** A tagged bot gets the message, and its answer comes into the chat. It works from a laptop too, because the hub starts the connection.
- **[Linked Agents](../crates/links/SPEC.md)** writes down what the other system has to do, for any system.

- **Authors.** Every message says who wrote it: the user, a worker, Huxflux, a bot with its system, or a guest through a bot. Workers are told too, in one short line of the new message, so nothing earlier changes and the prompt cache keeps working. Every line of a bot is quoted, and its name can't be "you" or "Huxflux".
- **Bots as connections.** Each bot of a link has its own key and rights, so a key proves which bot writes. The user chooses who may write through it, and can mute it in one chat or everywhere.
- **Tags.** A message goes to the worker, to bots, to the user, or to several of them, by ID. The worker isn't told about what is for others. A message to the user is in "Needs you" and in a notification. After ten messages between a bot and a worker, the next one waits until the user says that they can go on, or the work is finished. The user can also stop them.
- **Shared bots.** Each message of a linked bot says who wrote it, and the hub takes it only from people whom the user chose. This is checked again with each message. Others are shown as guests. They can start chats and add to them, and never answer a question or a permission. They also start no tasks or projects, because these don't show who asked for them.

**Not built:** artifacts still have their own sign-in and don't use the link yet. A new name or picture of a bot is only taken over by linking again. Nothing has been tried with a real other system.
