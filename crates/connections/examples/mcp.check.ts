// What the official clients of MCP do against a hub. `tests/sdk.rs` plays the machine.
import assert from "node:assert/strict";
import { Client, StreamableHTTPClientTransport } from "@modelcontextprotocol/client";
import { EventsClientExtension } from "@modelcontextprotocol/client/ext/events";
import { TasksClientExtension } from "@modelcontextprotocol/client/ext/tasks";
import { Client as OldClient } from "@modelcontextprotocol/sdk/client/index.js";
import { StreamableHTTPClientTransport as OldTransport } from "@modelcontextprotocol/sdk/client/streamableHttp.js";

const { HUXFLUX_URL = "", HUXFLUX_KEY = "" } = process.env;
const address = new URL("/mcp", HUXFLUX_URL);
const about = { name: "check", version: "1.0.0" };

const tasks = new TasksClientExtension();
const events = new EventsClientExtension();
const client = new Client(about, {
  versionNegotiation: { mode: "auto" },
  capabilities: { elicitation: { form: {} } },
  extensions: [tasks, events],
});
const connect = (key: string) => new StreamableHTTPClientTransport(address, { authProvider: { token: async () => key } });
await client.connect(connect(HUXFLUX_KEY));
assert.equal(client.getNegotiatedProtocolVersion(), "2026-07-28");

const { events: known } = await events.list();
assert.deepEqual(known[0]?.delivery, ["poll", "push", "webhook"]);
const pushed = await events.subscribe({ name: "request.finished" });
assert.equal(pushed.deliveryMode, "push");
const polled = await events.subscribe({ name: "request.finished", delivery: "poll" });

const start = async (text: string) => {
  const started = await tasks.callTool({ name: "start_work", arguments: { text, title: "check" } });
  assert.equal(started.kind, "task");
  return started.kind === "task" ? started.task.taskId : "";
};
const id = await start("ask");
let asked = 0;
const done = await tasks.waitFor(id, {
  pollIntervalMs: 50,
  onUpdate: async (task) => {
    if (task.status !== "input_required") return;
    for (const question of Object.keys(task.inputRequests)) {
      asked += 1;
      await tasks.update(id, { [question]: { action: "accept", content: { name: "blue" } } });
    }
  },
});
assert.equal(asked, 1);
assert.ok(done.status === "completed");
assert.equal((done.result.structuredContent as { result: string }).result, "Done: ask");
for (const subscription of [pushed, polled]) {
  for await (const event of subscription) {
    assert.equal(event.data.request, id);
    break;
  }
}

const stopped = await start("wait");
// The client has nothing for this yet, so it is asked by hand.
const about2026 = {
  "io.modelcontextprotocol/protocolVersion": "2026-07-28",
  "io.modelcontextprotocol/clientCapabilities": { extensions: { "io.modelcontextprotocol/tasks": {} } },
};
const listening = await fetch(address, {
  method: "POST",
  headers: {
    authorization: `Bearer ${HUXFLUX_KEY}`,
    "content-type": "application/json",
    accept: "application/json, text/event-stream",
    "mcp-protocol-version": "2026-07-28",
    "mcp-method": "subscriptions/listen",
  },
  body: JSON.stringify({
    jsonrpc: "2.0",
    id: 1,
    method: "subscriptions/listen",
    params: { _meta: about2026, notifications: { taskIds: [stopped] } },
  }),
});
await tasks.cancel(stopped);
assert.equal((await tasks.waitFor(stopped, { pollIntervalMs: 50 })).status, "cancelled");
// It ends by itself, because this was its only task.
const heard = await listening.text();
assert.match(heard, /subscriptions\/acknowledged.*"working".*"cancelled".*"complete"/s);
await assert.rejects(tasks.get("orq_00000000000000000000000000000000"), { code: -32602 });

const { tools } = await client.listTools();
assert.equal(tools.length, 7);
const refused = await client.callTool({ name: "start_work", arguments: { text: "x", machine: "moon" } });
assert.equal(refused.isError, true);
const { resources } = await client.listResources();
assert.deepEqual(resources, []);
await client.close();
await assert.rejects(new Client(about).connect(connect("wrong")));

const old = new OldClient(about, { capabilities: {} });
await old.connect(new OldTransport(address, { requestInit: { headers: { authorization: `Bearer ${HUXFLUX_KEY}` } } }));
const given = await old.callTool({ name: "start_work", arguments: { text: "old", title: "old" } });
const request = (given.structuredContent as { id: string }).id;
const end = await old.callTool({ name: "get_request", arguments: { request, wait_seconds: 20 } });
assert.equal((end.structuredContent as { result: string }).result, "Done: old");
await old.close();
console.info("mcp: ok");
