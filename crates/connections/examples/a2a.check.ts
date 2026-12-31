// What the official client of A2A does against a hub. `tests/sdk.rs` plays the machine.
import assert from "node:assert/strict";
import { once } from "node:events";
import { createServer } from "node:http";
import * as a2a from "@a2a-js/sdk";
import { ClientFactory, RestTransportFactory } from "@a2a-js/sdk/client";

const { HUXFLUX_URL = "", HUXFLUX_KEY = "", HUXFLUX_CALLBACK = "" } = process.env;
const { TaskState } = a2a;

const connect = (key: string) => {
  const withKey: typeof fetch = (input, init) => {
    const headers = new Headers(init?.headers);
    headers.set("authorization", `Bearer ${key}`);
    return fetch(input, { ...init, headers });
  };
  return new ClientFactory({ transports: [new RestTransportFactory({ fetchImpl: withKey })] }).createFromUrl(HUXFLUX_URL);
};
const client = await connect(HUXFLUX_KEY);
const card = await client.getAgentCard();
assert.equal(card.name, "Huxflux");
assert.equal(card.skills.length, 3, "the card for this key");

const request = (text: string, message: object = {}, configuration: object = {}) =>
  a2a.SendMessageRequest.fromJSON({
    message: { messageId: crypto.randomUUID(), role: "ROLE_USER", parts: [{ text }], ...message },
    configuration,
  });
const send = async (...given: Parameters<typeof request>) => {
  const answer = await client.sendMessage(request(...given));
  assert.ok("status" in answer);
  return answer;
};
const text = (artifact?: a2a.Artifact) => {
  const content = artifact?.parts[0]?.content;
  return content?.$case === "text" ? content.value : undefined;
};

const asking = await send("ask");
assert.equal(asking.status?.state, TaskState.TASK_STATE_INPUT_REQUIRED);
const done = await send("blue", { taskId: asking.id, contextId: asking.contextId });
assert.equal(done.status?.state, TaskState.TASK_STATE_COMPLETED);
assert.equal(text(done.artifacts[0]), "Done: ask");

const seen: string[] = [];
let state: a2a.TaskState | undefined;
for await (const { payload } of client.sendMessageStream(request("more", { contextId: asking.contextId }))) {
  assert.ok(payload);
  seen.push(payload.$case);
  if (payload.$case === "artifactUpdate") assert.equal(text(payload.value.artifact), "Done: more");
  if (payload.$case === "statusUpdate" || payload.$case === "task") state = payload.value.status?.state;
}
assert.equal(seen[0], "task");
assert.equal(state, TaskState.TASK_STATE_COMPLETED);

const running = await send("wait", {}, { returnImmediately: true });
const followed = (async () => {
  let last: a2a.StreamResponse["payload"];
  for await (const { payload } of client.resubscribeTask(a2a.SubscribeToTaskRequest.fromJSON({ id: running.id }))) last = payload;
  return last;
})();
const stopped = await client.cancelTask(a2a.CancelTaskRequest.fromJSON({ id: running.id }));
assert.equal(stopped.status?.state, TaskState.TASK_STATE_CANCELED);
const last = await followed.catch((error: Error) => assert.match(error.message, /has ended/));
if (last?.$case === "statusUpdate") assert.equal(last.value.status?.state, TaskState.TASK_STATE_CANCELED);

const page = await client.listTasks(a2a.ListTasksRequest.fromJSON({ pageSize: 2, contextId: asking.contextId }));
assert.deepEqual([page.tasks.length, page.totalSize, page.nextPageToken], [2, 2, ""]);
assert.equal((await client.getTask(a2a.GetTaskRequest.fromJSON({ id: done.id }))).id, done.id);

const server = createServer(async (incoming, answer) => {
  let body = "";
  for await (const chunk of incoming) body += chunk;
  answer.end();
  server.emit("told", incoming.headers, a2a.StreamResponse.fromJSON(JSON.parse(body)));
});
server.listen(Number(new URL(HUXFLUX_CALLBACK).port), "127.0.0.1");
await once(server, "listening");
const authentication = { scheme: "Bearer", credentials: "secret" };
const told = once(server, "told");
const called = await send("ask", {}, { taskPushNotificationConfig: { url: HUXFLUX_CALLBACK, token: "mine", authentication } });
const configs = await client.listTaskPushNotificationConfig(
  a2a.ListTaskPushNotificationConfigsRequest.fromJSON({ taskId: called.id }),
);
assert.equal(configs.configs[0]?.url, HUXFLUX_CALLBACK);
const [headers, news] = await told;
assert.equal(headers.authorization, "Bearer secret");
assert.equal(headers["x-a2a-notification-token"], "mine");
assert.equal(news.payload.value.id, called.id);
await client.deleteTaskPushNotificationConfig(
  a2a.DeleteTaskPushNotificationConfigRequest.fromJSON({ taskId: called.id, id: configs.configs[0]?.id }),
);
server.close();
server.closeAllConnections();

const missing = client.getTask(a2a.GetTaskRequest.fromJSON({ id: "orq_00000000000000000000000000000000" }));
await assert.rejects(missing, (error: Error) => error.constructor.name.includes("TaskNotFound"));
await assert.rejects((await connect("wrong")).listTasks(a2a.ListTasksRequest.fromJSON({})));
