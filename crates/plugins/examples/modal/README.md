# Modal

Runs agents on machines in your own Modal account. It is off until you approve it, and it isn't part of the hub's program. It uses [Modal's own package](https://www.npmjs.com/package/modal), which you install here.

**It never ran against the real Modal.** Everything here was tested with a copy of the service on one computer, made from Modal's published protocol.

## Set it up

It needs Node 22.21 or newer, and a workspace at Modal. In these calls, `…` is `/v1/plugins/huxflux.modal`.

1. In this folder: `npm ci --ignore-scripts --omit=optional`. It installs exactly the versions in `package-lock.json` and runs nothing of them. The hub never installs anything itself: it copies this folder, and what you approve is what runs.
2. Make an image with the hub's programs, as below.
3. `POST /v1/plugins {"from": "/full/path/to/modal"}`
4. `POST …/approve {"copy": "…"}`, with what `GET /v1/plugins` shows as waiting. It also shows where to find what the next step needs.
5. `POST … {"secrets": {"MODAL_TOKEN_ID": "ak-…", "MODAL_TOKEN_SECRET": "as-…"}}`
6. Let the sandboxes reach your hub: choose a relay with `huxflux remote`, or set `address` in `settings.json` to an address of the hub with HTTPS that works from anywhere. It has to use port 443.
7. `POST /v1/sandboxes {"name": "Box", "kind": "huxflux.modal", "image": "registry.example/box:1"}`

## The image

It needs `huxflux` and `hux` for Linux in its `PATH`, in the version of your hub, next to Git and the coding agents that you use:

```dockerfile
FROM ubuntu:24.04
RUN apt-get update && apt-get install -y git ca-certificates
COPY huxflux hux /usr/local/bin/
```

Push it to a registry that everyone can read, or publish it in your Modal workspace with Modal's own tools and write `modal:` before its name. **Use a new tag after each update of the hub.** Modal may keep what it got for an old one. If the programs are missing or have another version, the sandbox says so.

Modal's package can copy files into a sandbox, but does that through hosts that are known only while it runs. This plugin would need the right to reach them all, so the programs come with the image instead.

## Files don't stay

When a sandbox ends, its files are gone. Before the hub ends one, it saves unfinished work to a branch, or to your computer. If neither works, it asks you. Sign in to the coding agents again in each new sandbox.

- **The end can't be moved** while one runs. Stop it, and start it again.
- **If Modal refuses new limits,** the sandbox is ended at once, with everything in it. Work that wasn't pushed is lost then.
- Modal can end one early, for example when a machine fails. Let agents push often.

## What it costs

Modal charges for the time that a sandbox runs. Its package doesn't name prices, so look at your plan, and set a budget there. A sandbox ends after four hours, or after the `minutes` you choose. Modal ends it itself five minutes later if the hub is away.

## What Modal holds, and what it doesn't

- **Hosts:** yes, outside of the sandbox. Names are open only for HTTPS at port 443. An IP address is open at every port.
- **Credentials** of the profile are added outside, so remotes must start with `https`. Agents can't see them, but Modal and this plugin can. For those hosts, Modal reads the requests.
- **Single ports:** no. A profile that names a port is refused.
- **One sign-in for all sandboxes:** no.

## What is in here

| File | What it does |
|---|---|
| `main.ts` | Reads the hub's questions and answers them |
| `sandboxes.ts` | Makes, changes, ends and lists them |
| `policy.ts` | Turns the profile into Modal's rules for the network |
| `boot.ts` | The first thing that runs in a sandbox |
| `problems.ts` | Says what the user can do |
| `huxflux.ts` | What the hub asks for |

To update Modal's package, change its version in `package.json`, run `npm install --package-lock-only --ignore-scripts`, read what changed, and run the tests with `cargo nextest run -p huxflux-cli --run-ignored only -E 'test(/^modal::/)'`.

## Not from the package

These parts are guesses: that one can run for 24 hours, that a sandbox counts as ready once its first program runs, how long a name stays taken after an end, and that programs in there trust the certificate with which Modal adds credentials.
