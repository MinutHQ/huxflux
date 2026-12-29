# Similar systems

Researched on 2026-12-28, to learn from others before building. **Read** means we read the project's own documentation. **Reported** means search results or articles only, not checked further. These projects change quickly.

## Overview

| System | What it is | Artifacts | Extending it | Basis |
|---|---|---|---|---|
| [T3 Code](https://github.com/pingdotgg/t3code) | Open source app for many coding agents: a Node server with web, desktop and mobile clients | HTML visuals in the conversation, MCP Apps, iOS and Android devices | Custom frontends, forks, workflows in TypeScript | Read |
| [Paseo](https://github.com/getpaseo/paseo) | Open source app for many agents, with a background server and native phone apps | Built-in browser | Command line, SDK, MCP | Read |
| [Paradev](https://github.com/superset-sh/superset) (was Superset) | App for many agents, MIT licence, some paid features | Browser with a design mode, Pages | Plugins, SDK, MCP | Read (overview) |
| [OpenBot](https://github.com/CopilotKit/OpenBot) | Self-hosted AI coworkers for companies, by CopilotKit | A page listing what Bots made, with versions | AG-UI for agents, MCP for tools | Read (overview) |
| [pi-rune](https://github.com/xiyeming/pi-rune) | Native desktop app for the Pi agent, in Rust and Rune, without a browser engine | File and Markdown previews, documents with versions | Pi's extensions | Read (overview) |
| [Pi](https://github.com/earendil-works/pi) | Small agent made to be extended | Through extensions | TypeScript extensions inside its process | Read |
| [Grok Build](https://github.com/xai-org/grok-build) | Terminal agent in Rust, open source | None found | Plugins, hooks, skills, MCP. Speaks ACP. | Read (overview) |
| [Claude Code and Claude Desktop](https://code.claude.com/docs/en/artifacts) | Agent and apps by Anthropic | Hosted HTML pages with comments, sharing and live data | Plugins, MCP | Read (artifacts) |
| [Codex app](https://openai.com/index/codex-for-almost-everything/) | OpenAI's agent app | Previews of PDFs, spreadsheets, slides and documents. [iOS simulator](https://github.com/openai/plugins/tree/main/plugins/build-ios-apps) through a plugin. | Plugins | Reported |
| [Cursor](https://cursor.com/changelog/02-24-26) | Editor and cloud agents | Videos, screenshots and logs that show the work | | Reported |
| [Antigravity](https://antigravity.google/docs/artifacts/) | Google's agent app | Plans, walkthroughs, screenshots and recordings that people comment on | | Reported |
| [Capy](https://docs.capy.ai/captains) | Hosted agents in cloud machines. A Captain runs a crew of threads. | | API, automations | Reported |
| Conductor | Mac app for parallel agents | | | Reported |
| [Vibe Kanban](https://github.com/BloopAI/vibe-kanban) | Board for many agents | Browser preview | | Read: it is closing down |

- Several projects are called OpenBot. We mean CopilotKit's.
- There are two projects called pi-rune. We could only read one.
- Conductor was bought by Meta in November 2026. Reports disagree on whether the product continues.

### Projects for artifacts only

| Project | What it is | What it lacks for us |
|---|---|---|
| [Agent Artifact Protocol](https://github.com/deependras1110/agent-artifact-protocol) | A draft standard with schemas and tests, Apache 2.0. Strong on stored records, permissions and isolation. | Moving artifacts between servers, comments, kinds |
| [Open Artifacts](https://github.com/open-artifacts-ai/open-artifacts) (open-artifacts.com) | A hosted and self-hosted product with sharing and comments, MIT | It is a product, not a standard |
| [Open Artifacts](https://github.com/openartifactsai/open-artifacts) (was baoyu-design) | A local format and editors for nine kinds, Apache 2.0 | Teams, exchange between servers |
| [Open Artifacts](https://github.com/emaxe/open-artifacts) (emaxe) | Self-hosted pages for agents, MIT | The same |

Read in their own documentation. This is why we design a small protocol for exchange, see [007](./007-open-artifacts-protocol.md).

## What this means for us

**T3 Code is the closest.** It already has several things we planned: many agents behind adapters, remote machines, delegation between agents, an MCP server for outside agents, MCP Events, and workflows that survive a restart. These alone don't set Huxflux apart.

Where our plan differs from what we read there:

| | T3 Code | Huxflux |
|---|---|---|
| **Projects** | A project points to a folder. An agent can delegate to others. | A leader runs the project: tasks, dependencies, gates and merging the results |
| **Customizing** | Replace the frontend or keep a fork | Plugins with server and client parts, so a fork is rarely needed |
| **Artifact kinds** | Fixed: HTML and devices | Plugins can add kinds |
| **Outside agents** | MCP | MCP, with Tasks and Events, and A2A |

**Capy is the model for projects.** Its Captain is close to our leader. We could not open its documentation from here, so this comes from search results about it on 2026-12-29:

| | Capy | Huxflux |
|---|---|---|
| **Who leads** | A Captain, advised to be one per project | The leader, exactly one per project |
| **Waking up** | Once for several threads that finish close together | The same |
| **What it remembers** | Its plan and rules, in its own Drive | The hub holds the plan, so another agent can take over |
| **Limits** | Money with a hard stop, machines running at once, allowed models | Money, tokens or time; workers; machines and harnesses. **Allowed models are missing.** |
| **Before spending** | One proposal with goal, limit and crew, approved by the user | Separate questions. **One proposal is better.** |
| **What needs the user** | One "Needs you" list | Saved questions. **One list for all projects is missing.** |
| **Where it runs** | Its cloud | The user's machines and their own cloud |

The bold points are proposals for [003](./003-projects-and-terminology.md), not decisions yet.

"Differs" means we found nothing about it in the pages we read, not that it is impossible there.

## What we take from each

| Lesson | From | In our design |
|---|---|---|
| Use MCP Apps instead of inventing frame messages | T3 Code, MCP | One frame for artifacts, plugins and other servers' interfaces |
| Let the agent check its page before publishing | T3 Code | `artifact_check` |
| Simulators may be on another machine than the agent | T3 Code | A live session names its own machine |
| Reuse serve-sim for iOS | Expo, Codex | First iOS helper, replaceable |
| Refuse to publish over a newer version | Claude Code | `base_version` |
| Pages have no network unless allowed | Claude Code, MCP Apps | No network by default |
| Results are evidence: show the work, not only the diff | Cursor, Antigravity | Artifacts as evidence for tasks and gates |
| Comment on a result and send it back to the agent | Antigravity, Claude Code | Comments with places |
| Terminals run in a process that survives a restart | Paseo | Runner is separate from the hub |
| Drop a client that can't keep up, never slow the others | Paseo | Limits per connection, and skipped video frames |

## What we do differently

- **Extensions inside the main process** (Pi) are simple, but one can crash or read everything. Our plugins are separate programs.
- **Artifacts only on the vendor's servers** (Claude Code). Ours are on the user's hub and work offline.
- **A single kind of artifact** made to fit everything. We have stored and live, and plugins add kinds.
- **Companies close or are bought** (Vibe Kanban, Conductor). Open formats, export and self-hosting protect users.

## Protocols others use

| Protocol | Used by | Our decision |
|---|---|---|
| **ACP** | T3 Code, Grok Build | Already planned, for agents we run |
| **MCP** | Almost all | Already planned, for tools and outside agents |
| **MCP Apps** | T3 Code, and reported for Claude, ChatGPT and VS Code | **Added** for artifacts and plugin client parts |
| **AG-UI** | OpenBot | Not in the first version. It connects an interface to an agent, which our client API does. An adapter could be a plugin. |
| **A2A** | Not found in the pages we read | Still planned, for general agents outside Huxflux |
