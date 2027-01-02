# computer

Lets an app find out which machine of a hub is the computer it runs on, also when the hub is somewhere else.

**Public surface**

| Item | What it does |
|---|---|
| `Computer::this` | The computer that this program runs on. Missing where the system has no ID that programs may read, such as on a phone. |
| `Computer::mark` | A text about it that can be given to others |
| `Computer::made` | Whether a mark is of this computer |

## How it works

Each system has an ID for its computer: `/etc/machine-id` on Linux, and the hardware's UUID on a Mac. It never leaves the computer. A mark is a salt, a colon, and the SHA-256 of `huxflux computer`, the salt and the ID, with a line break between them, in hexadecimal. So only who knows the ID can tell what computer it is, and two marks don't show that they are of the same one.

- **The runner** sends one with each connection, with a salt of its own. It is the `computer` of a machine in the API.
- **An app** asks `Computer::made`. `Sdk::is_this_computer` does that.

It says nothing about users. Another account on the same computer has the same ID, so an app must still see if it can open a folder.
