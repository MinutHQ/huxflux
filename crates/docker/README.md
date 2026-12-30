# docker

Sandboxes as containers, for the standard in [`sandboxes`](../sandboxes). Only the `cli` crate knows this one.

- **No network at all** (`--network none`). The only ways out are sockets in a folder that the container can't change. The caller holds their other ends through `Exits`.
- **No rights:** no capabilities, no new privileges, Docker's own filter for system calls, at most 4096 processes, and the number of the user who runs the hub.
- **Three folders:** its home, which stays when it is stopped, and two that are read-only: the ways out, and Huxflux's own programs. Docker's socket is never among them.
- **The image is the user's.** It needs the coding agents and tools to use in it, and a C library at least as new as the one that Huxflux was built with.

Containers share the system's kernel, so a flaw there opens everything. If the hub runs as root, so do the programs inside, though without its rights.

It works only with a hub on Linux. Docker without root gives files other owners and is untested.

## Tests

- `tests/` checks what Docker is told, with a small program in its place.
- `crates/cli/tests/sandboxes.rs` lets an agent try to get out of a real container. Those tests are ignored where Docker is missing. CI runs them by name, and they fail there if Docker doesn't work.
