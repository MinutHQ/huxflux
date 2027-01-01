# processes

What runs on this computer because of Huxflux, and where it listens. The system says it, never the text that a program prints. Only the [runner](../runner) uses it, and it knows nothing of agents or the hub.

**Owns:** no data. A `Reader` remembers what can't change about a process, so that looking again costs little.

**Public surface**

| Item | What it does |
|---|---|
| `Reader::read` | Everything that was started here and still runs, with memory and ports |
| `Reader::describe` | A name and command to show, with what looks like a secret replaced by `•••` |
| `Reader::below`, `Reader::identity` | A process with all below it, and what tells it from a later one with the same number |
| `Reader::server` | Where to connect to a port, if nothing but the given processes can answer there |
| `stop` | Asks a process and all below it to end, then ends them by force |
| `Root` | A process that the runner started itself, and what of it isn't worth showing |
| `MARK` | The variable that everything started here inherits |

## Whose is it

1. **What descends from a process that the runner started belongs to it.** The kernel says so, and no program can change it. With limits that is everything, because nothing gets out of its process namespace.
2. **Otherwise the mark counts.** A program without limits can cut itself loose, like a server started with `setsid` after its shell ended. It still has the variable.

The mark is no secret and gives no rights. A program without limits can remove it or name another agent, which only makes a process of its own show up in the wrong place. One with limits can't, because its mark is ignored. Another process can't be claimed that way: a mark is only read from the process itself.

A process is known by its number together with the moment it began. So a number that is used again is another process, and `stop` checks it once more after it holds the process, before it sends anything.

## On a Mac

The same, read with the system's `libproc` and `sysctl`, through the crates `libproc` and `sysinfo`. Building the first one needs Apple's developer tools. What is different:

- **Nothing keeps programs with limits in a place of their own.** So everything that was once seen below an agent is remembered as its own. A program that detaches itself before the next look counts by its mark, which it could have changed to that of another agent.
- **The system can hide the variables of its own programs,** such as `/bin/sh` and `/usr/bin/tail`, and then they have no mark. One that was started in the background by a shell that ended before the next look isn't found. In a terminal it is, because it stays in the session of the terminal's shell.
- **The guard of the limits,** which [sandbox](../sandbox#on-a-mac) starts next to a program, isn't listed.
- **`stop` can't hold a process.** It checks it right before each signal. Numbers go up to 99998 before one is used again.
- **`Reader::server` sees only programs of the same user.** If another user of the computer listens at the same port in a way that both can, it isn't noticed.

## What an agent keeps for itself

Its adapter, servers for tools and languages, and a shell that it keeps open aren't its work. They aren't listed, and don't keep the program of an idle agent.

1. **What ran before the first message.** The agent had nothing to do until then.
2. **What it talks with:** a child whose input and output both lead to the agent, or to such a helper. It must be at least a second old, because a new process still has those of its parent.

Everything else counts as work, also in doubt. So what is wrongly counted stays in the list, where the user can stop it, and nothing is ended by mistake. What can't be told apart:

- A helper that the agent talks with in another way, such as over a port, and what a helper starts for itself, such as the browser of a tool. If they start after the first message, they count as work.
- A helper that goes on after its agent has ended counts as work too, because nobody talks with it any more.
- A command whose input and output the agent both keeps open counts as a helper. So does one that runs in the foreground of a shell that is kept open, if it uses the input and output of that shell. Claude Code gives commands a file as their output. For the others, nobody has looked with a real one.

A process that has ended but that nobody asked about (a zombie) doesn't run.

## What is missed

- **Without limits:** programs that something else starts for the agent, such as a container of Docker, `systemd-run` or `cron`, and those that cut themselves loose and remove the mark.
- Only TCP. No UDP and no Unix sockets.
- Programs of another user on this computer, whose files the system doesn't show.
- **Windows:** there, `read` is `Unsupported`.

## What it costs

One look at 200 agents with 6 processes each takes 26 ms without limits and 56 ms with them, on one core of a cloud computer. The runner looks once a second while something can start, about every two seconds when it is quiet, and not at all when nothing runs. So it is 1 to 6 % of one core in that case, and next to nothing for a few agents.

Listing what listens in a network takes the system over a millisecond, however small the network is. So with limits it is asked only when the programs in there have other sockets than before, and at every tenth look, for one that began to listen late.

On a Mac, nobody has measured it with many agents yet.

Measure it with `cargo nextest run --release -p huxflux-processes --run-ignored only --no-capture`.

## Tests

`tests/` starts real programs in Python, on Linux some of them in restricted processes of `bwrap`. They run on Linux and on GitHub's Macs. Those Macs don't hide the variables of the system's programs, as others can.
