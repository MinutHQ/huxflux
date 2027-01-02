# merging

[`documents`](../documents) as WebAssembly, so that a server in JavaScript merges exactly as the hub does.

[`packages/common-artifacts-editing`](../../packages/common-artifacts-editing/README.md) builds it, and has everything around it in TypeScript. There are no rules here, so its tests are there too.

**A panic can't be caught in WebAssembly.** It ends all documents that are open, and they have to be opened again from what was saved.
