# store

SQLite for the hub: one writer that groups work into batches, readers that never wait for it, the event log and migrations.

- **`Store::write`** runs a closure in a transaction. It returns after the data is safely saved. An error undoes only that closure's changes.
- **`Store::read`** runs a closure on a consistent snapshot. `current_seq` gives the event number it was accurate at. In a write, `next_seq` is the number that its next event gets.
- **`Tx::publish`** adds an event in the same transaction as the change it describes. `NewEvent::new` makes it from an enum that is `Happened`, so the description of the API has its content.
- **`Store::events_after`** and **`Store::subscribe`** replay saved events and follow new ones.

Knows nothing about features. Each feature brings its own migrations and SQL.

## Secrets

Whatever somebody could use elsewhere is encrypted before it is saved, such as passwords, keys and the addresses of webhooks. What the hub only has to recognize, such as its own tokens, is a hash.

- **In SQL:** `seal(text, place)` and `unseal(text, place)`. `place` names the row, so a secret that is moved to another one can't be read. `mark(text)` is always the same for the same text, to compare something without saving it.
- **The key** is in a file next to the database: `hub.key` for `hub.db`. Only the user can read it. It is made the first time. On Windows, it has the rights of its folder.
- **It protects copies of the database,** such as a backup or a file that is sent to somebody. It doesn't protect against programs that run as the user without limits, because they can read both files.
- **Moving to another computer:** copy the whole folder. Then the key is with it, so keep such a copy as safe as the passwords.
- **If the key is missing or wrong, the hub doesn't start** and says what to do. A new key would hide that the old one is gone. `huxflux forget-secrets` makes one and deletes only what can't be read anymore. A key that doesn't fit stays as `hub.key.old`.
- **Databases from before** are encrypted at the first start. After that, the file is written anew, because deleted data could still be in it. Older copies keep their secrets as they were.
- **`SealedFile`** keeps one text in a file outside the database, with a key of its own next to it. It is for what is needed when the database can't be opened.
- **Not in the system's keychain:** a hub in the background can't ask the user to unlock it, and it couldn't be tried on macOS and Windows.

A feature with secrets has `FORGET_SECRETS`, which the hub runs when the key is lost, and `SAVED_SECRETS`, which selects all of them. The hub uses it to take them out of crash reports. A test fails if one is missing.
