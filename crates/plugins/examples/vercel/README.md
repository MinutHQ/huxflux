# Vercel Sandbox

Runs agents on machines in your own Vercel account. It is an example for authors, and also the plugin to use. It isn't part of the hub's program, and is off until you approve it.

**It never ran against the real Vercel.** Everything here was tested with a copy of the service on one computer, made from Vercel's published client.

## Set it up

It needs Node 22.21 or newer, and a team at Vercel. In these calls, `…` is `/v1/plugins/huxflux.vercel`.

1. Make an empty project at Vercel, only for this. A team only for this is safer still, because the token can do everything in its team.
2. `POST /v1/plugins {"from": "/full/path/to/vercel"}`
3. `POST …/approve {"copy": "…"}`, with what `GET /v1/plugins` shows as waiting. It also shows where to find what the next step needs.
4. `POST … {"secrets": {"VERCEL_TOKEN": "…", "VERCEL_TEAM_ID": "team_…", "VERCEL_PROJECT_ID": "prj_…"}}`
5. Let the sandboxes reach your hub: choose a relay with `huxflux remote`, or set `address` in `settings.json` to an address of the hub with HTTPS that works from anywhere.
6. `POST /v1/sandboxes {"name": "Box", "kind": "huxflux.vercel", "image": "vercel/sandbox/universal:latest"}`

The hub sends its own programs along. If it runs on a Mac, set `linux_programs` in `settings.json` to a folder with `huxflux` and `hux` for Linux.

## Sign in to the coding agents

Vercel's image has Claude Code, Codex, OpenCode and Pi. Open a terminal on the machine and sign in with the agent's own command. The sign-in stays with this sandbox until you delete it. Huxflux never reads it. An agent in there can.

## Repositories

Give the profile a credential for the code host, with a token that ends soon and reaches only the needed repositories. Vercel adds it to requests, so remotes must start with `https`. Agents push their work as usual. A stopped sandbox keeps what wasn't pushed, and a deleted one doesn't.

## What it costs

Vercel charges for the time that a sandbox runs, and for keeping the files of a stopped one. Its packages don't name prices, so look at your plan. To keep it small:

- A sandbox ends after four hours, or after the `minutes` you choose. Vercel ends it itself five minutes later if the hub is away.
- `GET /v1/sandboxes` shows what runs and since when.
- Delete what you don't need any more. A stopped one still keeps one copy of its files.

The Hobby plan allows 45 minutes for one start. Choose fewer there.

## What Vercel holds, and what it doesn't

- **Hosts:** yes, outside of the sandbox. Your hub or its relay and the services of the coding agents are always open.
- **Credentials** of the profile are added outside. Agents can't see them, but Vercel and this plugin can.
- **Single ports:** no. A profile that names a port is refused.
- **One sign-in for all sandboxes:** no, because a drive can be used by only one at a time.

## What is in here

| File | What it does |
|---|---|
| `main.ts` | Reads the hub's questions and answers them |
| `sandboxes.ts` | Makes, changes, stops and lists them |
| `policy.ts` | Turns the profile into Vercel's rules for the network |
| `api.ts` | Sends requests, and repeats those that can be repeated |
| `archive.ts` | Packs files the way Vercel wants them |
| `huxflux.ts` | What the hub asks for |

## Not from the client

These parts are guesses: what Vercel answers if a name is taken, whether the first of several fitting hosts counts, how long a sandbox takes to end, that everything a program started ends with its sandbox, and that programs in there trust the certificate with which Vercel adds credentials.
