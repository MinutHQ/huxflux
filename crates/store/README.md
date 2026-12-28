# store

SQLite for the hub: one writer that groups work into batches, readers that never wait for it, the event log and migrations.

- **`Store::write`** runs a closure in a transaction. It returns after the data is safely saved. An error undoes only that closure's changes.
- **`Store::read`** runs a closure on a consistent snapshot. `current_seq` gives the event number it was accurate at.
- **`Tx::publish`** adds an event in the same transaction as the change it describes.
- **`Store::events_after`** and **`Store::subscribe`** replay saved events and follow new ones.

Knows nothing about features. Each feature brings its own migrations and SQL.
