# hux

The `hux` command: an agent's tools for harnesses that can't use MCP, such as Pi. People don't use it. The plan is in [004](../../plans/004-protocols.md#tools-as-commands).

```
hux                            the agent's tools
hux save_task --help           the options of one
hux save_task --title "…"      calls it
```

**Public surface:** `run`, `Terminal`, `SOCKET` and the exit codes, and `run_inside` for [restricted processes](../sandbox): there, `hux` starts first and connects the program with what is outside. On a Mac, it also ends what the program leaves running. The program itself is in [cli](../cli), so it ships with `huxflux`.

## Rules

- **It knows no tools.** Commands, options and help come from the same definitions as MCP, so a new tool needs nothing here.
- **It has no key and can't get one.** It asks the runner through a socket that belongs to one agent's program. Without it, it does nothing, and never uses the user's login. That is why it depends on no other crate of ours.
- **A shell never takes "not yet" for success.** When the user has to approve something, it returns at once with exit code 3. Other codes: 0 done, 1 failed, 2 wrong use.
- **Errors say what to do next,** and go to the error output. With `--json` everything goes to the normal output.

- **A picture is saved by `hux`,** as a new file in the temporary folder. So it is only where the agent can write, and never over another file.

## In place of `security`

Started under the name `security`, it stands in for the Mac's own program: for a harness with limits that looks up [its login in the Keychain](../harness/README.md#a-login-in-the-keychain). It understands only reading one entry and replacing one, and refuses every other word. The runner decides.

## Options

**Chrome starts it too.** With the address of our extension as its first argument, it is no command: it passes messages between the extension and the runner, and reads none of them. See [chrome](../chrome).

A tool can take plain words in place of options, such as `hux browser click e7`. Its definition says so.


An option for a list can be given more than once. `-` as a value reads it from the standard input, for long texts. All options can also be one JSON object. Values are checked for their type here, and by the hub for everything else.
