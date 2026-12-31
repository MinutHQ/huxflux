# hostkit

For tests only. `code_host_suite!` runs the tests that every connection to a code host has to pass, whether it is a crate or a plugin.

Its adapter's tests give it a `Place`: a server on the same computer that speaks that host's API, and a `CodeHost` that asks it. The suite describes pull requests in Huxflux's own terms. The place translates them into the host's API, and what comes back must mean the same.

The suite knows nothing about any host. What only one host does belongs in the tests of its adapter.

`World` is a hub with workers that asks a code host while time passes only when the test says so. It shows what a whole day costs, and whether agents hear the news.
