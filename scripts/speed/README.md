# Speed test

Measures today's server and the new one with the same script, the same simulated agents and the same data.

```
cargo build --release --locked -p huxflux-cli -p huxflux-hux
scripts/speed/run.sh <today> target/release/huxflux <work> prepare
scripts/speed/run.sh <today> target/release/huxflux <work> run --rounds 5
scripts/speed/run.sh <today> target/release/huxflux <work> table
```

`<today>` is a folder with today's server, built in it: `dist/index.js` and its `node_modules`. `<work>` is an empty
folder with about 3 GB of space. It needs Linux, Node 22, Rust, Python and Git, and has to run as root, because it
runs everything without a network.

`prepare` makes the data once: 300 chats of 500 messages, imported into the new server with its own importer, and a
repository of 100,000 files. `run` adds a line to `<work>/results.jsonl` for every test. Choose tests with
`--tests 10,50,200,200x5,large,start,data,burst`. Five rounds take about 15 minutes on a quiet machine with 4 processors.

| Test | What it measures |
|---|---|
| `start` | From launch to the first answer, with an empty home and again, and memory without work |
| `data` | The same with 300 chats, the list of chats, and opening 30 long ones |
| `10`, `50`, `200` | That many agents, each writing 20 pieces of text a second: delay, loss, memory, processor time |
| `200x5` | 200 agents with 5 pieces a second, for a machine that can't keep up otherwise. Not in the default set |
| `burst` | 10 agents with 1000 tool calls each, as fast as the server reads them. A server that reads slowly holds the agents back, so its delay is shorter: compare when half and all are shown |
| `large` | The repository of 100,000 files: start of watching, longest pause, time until a changed file shows |

To see what a change does, `run --before <program>` lets an earlier build of the new server take turns with the new one,
instead of today's server.

## How to read the results

- The servers take turns, and who begins changes every round. A line has the load of the machine and any failure.
- Memory is what each process has in RAM. `all` adds the processes, so it counts what they share more than once.
  `all_without_sharing` doesn't. The agents are never counted.
- `processors` says who worked while the agents wrote: 1 is one processor in full use, all the time.
- Each piece of text has the time at which the agent wrote it. The delay ends when an app has it.
- `agent.rs` is the agent for both. It speaks the protocol of each server, as today's simulated agent has no times.
- The disk's cache is warm, so a start after the machine started takes longer.
- The new server needs an adapter for some real agents, such as Claude. It isn't part of this test.
