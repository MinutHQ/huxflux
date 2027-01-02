# files

Files that users and agents send each other. [Artifacts](../artifacts) are stored here too.

**Owns:** the content of files, uploads that aren't finished, who may read a file, and what still uses it. Tables start with `files`.

**Public surface**

| Item | What it does |
|---|---|
| `Files` | The folder with the content. `remove_unused` cleans it up. |
| `Files::largest` | The most that one file may have |
| `use_file` | Keeps a file for something, such as a message, and gives others access |
| `keep_picture` | The same for a small picture that the user uploaded, such as of a bot |
| `stop_using` | Ends that |
| `Files::content`, `start_of` | Content for a feature that has checked who asks, and that makes it safe itself |
| `Pixels` | How wide and high a picture is as it is shown, known from when it arrived |
| `Files::zip`, `ZipEntry` | Several files as one `.zip`, for a feature that has checked who asks |
| `attachment` | The header that saves a download under a name |
| `receive_file` | Saves a whole file that arrives in one request, such as from another system |
| `uses_of` | What needs a file now |
| `find_missing` | Which files somebody still has to send. The others then stay for a day. |
| `save_file` | Stores small content that the hub already holds, such as an image from an agent |
| `routes` | Uploads and downloads, for clients and machines |
| `file_for` | What is known of a file, for someone who can read it |
| `StoredFile`, `Upload`, `Who`, `Limits` | Data |

## Uploads

A file is known by the SHA-256 of its content, so equal files are stored once.

1. `POST /v1/uploads` with the hash and size of each file. The answer says how much the hub has.
2. `PUT /v1/uploads/{hash}` for each part, with its place in `Content-Range`.
3. After a lost connection, start again at 1. It continues where it stopped.

## Rules

- **A file can be used only when it is complete and matches its hash.** It appears and disappears inside a database write, one at a time, so nothing can see half a file.
- **Knowing a hash gives nothing.** Whoever uploaded a file or was given it can read it. Others hear the same as for a file that doesn't exist, and must upload it themselves.
- **A file that is about to be used is never removed.** It goes a day after its last use ended, or after a client was last told that it is here. An unfinished upload goes a day after its last part.
- **Nothing that a file contains can run.** Only PNG, JPEG, GIF and WebP are shown, by their content and not their name. Everything else is a download.
- 256 MB for a file and 20 GB for all together by default. Announced uploads count in full.

## Not here yet

Smaller copies of large images. They need an image library.
