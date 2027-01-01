# Bots in chats

A bot of another agent system starts chats and work here for the user, under its own name. **Built.** It needs nothing but what MCP and A2A have.

## Connecting one

The result is always a connection with a name, a picture and rights. The bot then calls the hub over [MCP or A2A](../crates/connections/GUIDE.md).

- **By signing in:** the user presses "Connect Huxflux" in the other system, and allows it in their Huxflux app with the code that their browser shows. This is the OAuth of the MCP specification, for A2A too.
- **With a key,** for scripts: the user adds the connection and copies its key.

What holds for both:

- **Everything that comes with this access is the bot.** The hub can't tell who uses it there. That is decided in the other system, and the rights of the connection are the limit for all of them. The user reads this where they grant the rights.
- **The user can change the name, the picture and the rights at any time,** which counts at once. Messages from before stay as they were.
- **Removing it** ends its access and its work.

## In a chat

- **Every message says who wrote it:** the user, a worker, Huxflux or a bot. Apps always show that it is a bot.
- **What a bot writes is never the user's word.** The worker gets it quoted, with who wrote it, and it can't be the reason for a permission. A bot can't be called "you" or "Huxflux".
- **Tags decide who a message is for:**

| Tag | Goes to |
|---|---|
| None | The worker |
| The bot that began the chat | That bot |
| The user, by a bot or worker | The user: in "Needs you", with a notification |
| Several | All of them |

- **The bot hears it as a question about its work,** and answers it like one: `TASK_STATE_INPUT_REQUIRED` in A2A, `request.needs_input` in MCP. If its work there has ended, this is a new task in the same chat.
- **It sees only that message** and the results of its own work, and nothing else of the chat.
- **No endless talks.** After ten messages between a bot and a worker without the user or finished work, the next one waits for the user.
- **The user can mute a bot** in one chat or everywhere. It can't write then, and its work goes on.

## Left out on purpose

- **Writing to a bot in a chat that it didn't begin.** The hub would have to call the other system.
- **People behind a bot.** With one access, nobody can prove who they are.
