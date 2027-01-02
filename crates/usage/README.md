# usage

What agents use: tokens, cost and the usage limits of accounts. Only what harnesses report is shown, never a guess.

**Owns:** what each turn used, running sums per hour, and the newest limits. Tables start with `usage`.

**Public surface**

| Item | What it does |
|---|---|
| `UsageListener` | Counts what runners report, after the inner listener has handled it |
| `of_agent`, `of_turns` | What an agent used, and each of its turns |
| `of_project` | What a project used, with the part of its leader and each worker |
| `period` | By day and by account, for the last days in the user's time zone |
| `recent_usage` | Of the last 24 hours, 7 days and 30 days, by harness and by account, with the number of agents |
| `usage_limits` | The limits of accounts, and whether one holds up an agent now |
| `routes` | The same over HTTP |

**Events:** `usage.cost_added`, about `agent:<id>`, and `usage.limits_changed`, about `machine:<id>`. For tokens and context, `agent.tokens_used` and `agent.context_changed` come from [agents](../agents).

## What harnesses report

Read in the source of their ACP adapters, not measured.

| | Claude | Codex | Gemini | Pi |
|---|---|---|---|---|
| **Tokens** | Each call to a model | Each call to a model | One number for the whole message, and none if it is stopped or fails | No |
| **Written to the cache** | Yes | If it says so | No | No |
| **Cost** | Sum of the conversation | No | No | Sum of the conversation |
| **How full the context is** | Yes | Yes | Yes | Yes |
| **Usage limits** | When they change | When they change | Only that one is reached, without a time | No |

Antigravity isn't checked, because its source isn't public. Whatever it reports in ACP's form is counted.

## Rules

- **Not known is not zero.** A missing number stays missing, and `turns_unknown` says how many turns have none. With any of these, the real sum is higher.
- **Parts never overlap:** new input, read from the cache, written to it, and output. If they are less than the total, the harness didn't say what the rest was.
- **Nothing counts twice.** The numbers are saved together with the event that brought them, and a runner's event is handled once.
- **Numbers after the end still count.** A helper that an agent left running can report later. Once the next turn has begun, they count for that one.
- **Cost is a sum of the conversation,** so a turn has the difference from the last one. If a conversation was already going on when Huxflux first heard its cost, that turn's cost is unknown.
- **Cost is what the harness worked out,** not what the user pays with a subscription. Currencies are never added up.
- **Sums are kept per hour,** so any time zone can have its own days, and no request reads every turn. In zones that are half an hour off, the hour around midnight counts for the day in which it began.
- **A turn counts in the hour it began,** its tokens in the hour they were reported, and both for the project that the agent was in at that time.
- **An account belongs to a harness on one machine.** What was used before there could be several counts for the first one. Two machines with the same account are shown apart. Knowing more would need the harness's login, which Huxflux never reads.
- **Only work that went through this hub is counted.** What the user did with the same account elsewhere isn't known.
- **The name of a plan isn't known.** Claude and Codex only tell it together with who is signed in, which Huxflux never reads.
- **Limits are only what a harness sends by itself.** Huxflux doesn't ask for them. Once a limit has reset, how much of it is used is unknown until the harness says so again.
- **Not counted:** what Claude uses to shorten a conversation, because it is only in a sum that can't be told apart from the rest. The naming of agents is in `naming` of each agent.
