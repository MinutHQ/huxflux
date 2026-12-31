// Gives work to a hub over A2A, answers what it asks, and prints the result.
// HUXFLUX_URL=http://127.0.0.1:… HUXFLUX_KEY=… node a2a.ts "Fix the failing test in the billing code"
import { type Part, SendMessageRequest, TaskState, type Task } from "@a2a-js/sdk";
import { ClientFactory, RestTransportFactory } from "@a2a-js/sdk/client";

const { HUXFLUX_URL: url = "", HUXFLUX_KEY: key = "" } = process.env;
const text = process.argv[2] ?? "Say hello";

const withKey: typeof fetch = (input, init) => {
  const headers = new Headers(init?.headers);
  headers.set("authorization", `Bearer ${key}`);
  return fetch(input, { ...init, headers });
};
const client = await new ClientFactory({ transports: [new RestTransportFactory({ fetchImpl: withKey })] }).createFromUrl(url);

// Sending a message with the same `messageId` again after a lost answer starts nothing twice.
const say = async (text: string, more: object = {}): Promise<Task> => {
  const message = { messageId: crypto.randomUUID(), role: "ROLE_USER", parts: [{ text }], ...more };
  const answer = await client.sendMessage(SendMessageRequest.fromJSON({ message }));
  if (!("status" in answer)) throw new Error("A hub always answers with a task.");
  return answer;
};
const texts = (parts: Part[] = []) => parts.flatMap(({ content }) => (content?.$case === "text" ? [content.value] : []));

// Waits until the work has ended or needs someone. `sendMessageStream` tells each step instead.
let task = await say(text, { metadata: { "huxflux/title": "example" } });
console.info(`Started ${task.id}`);
while (task.status?.state === TaskState.TASK_STATE_INPUT_REQUIRED) {
  console.info(`Asks: ${texts(task.status.message?.parts).join(" ")}`);
  // Your agent or your user decides here.
  task = await say("blue", { taskId: task.id });
}
console.info(TaskState[task.status?.state ?? 0], texts(task.artifacts[0]?.parts).join("\n"));
