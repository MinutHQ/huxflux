// What a bot of a linked system says with the official client of A2A. `tests/sdk.rs` plays the machine.
import assert from "node:assert/strict";
import { type Message, SendMessageRequest, TaskState } from "@a2a-js/sdk";
import { ClientFactory, RestTransportFactory } from "@a2a-js/sdk/client";

const { HUXFLUX_URL = "", HUXFLUX_KEY = "" } = process.env;
const EXTENSION = "https://huxflux.dev/linked-agents/v1";

const withKey: typeof fetch = (input, init) => {
  const headers = new Headers(init?.headers);
  headers.set("authorization", `Bearer ${HUXFLUX_KEY}`);
  headers.set("a2a-extensions", EXTENSION);
  return fetch(input, { ...init, headers });
};
const factory = new ClientFactory({ transports: [new RestTransportFactory({ fetchImpl: withKey })] });
const client = await factory.createFromUrl(HUXFLUX_URL);
const card = await client.getAgentCard();
assert.ok(card.capabilities?.extensions.some(({ uri }) => uri === EXTENSION));

const send = (text: string, said: object, more: object = {}) => {
  const metadata = { [EXTENSION]: said };
  const message = { messageId: crypto.randomUUID(), role: "ROLE_USER", parts: [{ text }], metadata, ...more };
  return client.sendMessage(SendMessageRequest.fromJSON({ message }));
};
const from = (id: string) => ({ from: { kind: "person", id, name: id } });
const state = (answer: Message | { status?: { state: TaskState } | undefined }) =>
  "status" in answer ? answer.status?.state : undefined;

await assert.rejects(send("hello", {}), "it doesn't say who wrote");
await assert.rejects(send("hello", from("stranger")), "nobody let them in");
const done = await send("hello", from("kim"));
assert.equal(state(done), TaskState.TASK_STATE_COMPLETED);
assert.ok("contextId" in done);
const told = await send("Look at this", { ...from("robin"), tags: [{ kind: "user" }] }, { contextId: done.contextId });
assert.equal(state(told), TaskState.TASK_STATE_COMPLETED);
