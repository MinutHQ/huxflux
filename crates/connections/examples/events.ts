// Lets a hub call this program when an agent asks something or is done, then reads the news over MCP and answers.
// HUXFLUX_URL=… HUXFLUX_KEY=… HUXFLUX_WEBHOOK=https://agents.example.com/huxflux node events.ts "Fix the failing test"
// The address has to be below one of the connection's `callbacks`. Put your HTTPS proxy in front of PORT.
import { createServer } from "node:http";
import { Client, StreamableHTTPClientTransport } from "@modelcontextprotocol/client";
import { EventsClientExtension } from "@modelcontextprotocol/client/ext/events";
import { TasksClientExtension } from "@modelcontextprotocol/client/ext/tasks";

const { HUXFLUX_URL: url = "", HUXFLUX_KEY: key = "", HUXFLUX_WEBHOOK: webhook = "", PORT } = process.env;
const text = process.argv[2] ?? "Say hello";

const tasks = new TasksClientExtension();
const events = new EventsClientExtension({ webhook: { url: webhook } });

// Refuses each call that isn't signed with the secret of its subscription, is older than 5 minutes, or came before.
// A receiver that runs apart from the client uses `verifyWebhookRequest` instead.
const receive = events.createWebhookHandler();
const server = createServer(async (incoming, outgoing) => {
  const chunks: Buffer[] = [];
  let size = 0;
  for await (const chunk of incoming) {
    size += chunk.length;
    if (size > 256 * 1024) return void outgoing.writeHead(413).end();
    chunks.push(chunk);
  }
  const headers = Object.entries(incoming.headers).map(([name, value]): [string, string] => [name, String(value)]);
  const body = incoming.method === "POST" ? Buffer.concat(chunks) : undefined;
  const answer = await receive(new Request(webhook, { method: incoming.method, headers, body }));
  outgoing.writeHead(answer.status, Object.fromEntries(answer.headers)).end(await answer.text());
});
server.listen(Number(PORT ?? new URL(webhook).port), "127.0.0.1");

const client = new Client(
  { name: "example", version: "1.0.0" },
  { versionNegotiation: { mode: "auto" }, capabilities: { elicitation: { form: {} } }, extensions: [tasks, events] },
);
await client.connect(
  new StreamableHTTPClientTransport(new URL("/mcp", url), { authProvider: { token: async () => key } }),
);

// Before the work starts, so that nothing is missed. The client renews its subscriptions by itself.
type About = { request: string };
const asked = await events.subscribe<About>({ name: "request.needs_input", delivery: "webhook" });
const ended = await events.subscribe<About>({ name: "request.finished", delivery: "webhook" });

const started = await tasks.callTool({
  name: "start_work",
  arguments: { text, title: "example", key: crypto.randomUUID() },
});
if (started.kind !== "task") throw new Error(JSON.stringify(started.result.content));
const id = started.task.taskId;
console.info(`Started ${id}`);

const answering = (async () => {
  for await (const event of asked) {
    // An event says only which request it is about. The question is read with the key.
    const task = await tasks.get(event.data.request);
    if (task.status !== "input_required") continue;
    for (const [question, { params }] of Object.entries(task.inputRequests)) {
      console.info(`Asks: ${JSON.stringify(params)}`);
      // Your agent or your user decides here. `decline` turns the question down.
      await tasks.update(task.taskId, { [question]: { action: "accept", content: { name: "blue" } } });
    }
  }
})();

for await (const event of ended) {
  if (event.data.request !== id) continue;
  const task = await tasks.get(id);
  console.info(task.status, task.status === "completed" ? JSON.stringify(task.result.structuredContent) : "");
  break;
}
await asked.cancel();
await answering;
await client.close();
server.close();
server.closeAllConnections();
