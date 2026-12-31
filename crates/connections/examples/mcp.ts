// Gives work to a hub over MCP, answers what it asks, and prints the result.
// HUXFLUX_URL=http://127.0.0.1:… HUXFLUX_KEY=… node mcp.ts "Fix the failing test in the billing code"
import { Client, StreamableHTTPClientTransport } from "@modelcontextprotocol/client";
import { TasksClientExtension } from "@modelcontextprotocol/client/ext/tasks";

const { HUXFLUX_URL: url = "", HUXFLUX_KEY: key = "" } = process.env;
const text = process.argv[2] ?? "Say hello";

const tasks = new TasksClientExtension();
const client = new Client(
  { name: "example", version: "1.0.0" },
  { versionNegotiation: { mode: "auto" }, capabilities: { elicitation: { form: {} } }, extensions: [tasks] },
);
await client.connect(
  new StreamableHTTPClientTransport(new URL("/mcp", url), { authProvider: { token: async () => key } }),
);

// With the same `key`, sending this again after a lost answer starts nothing twice.
const started = await tasks.callTool({
  name: "start_work",
  arguments: { text, title: "example", key: crypto.randomUUID() },
});
if (started.kind !== "task") throw new Error(JSON.stringify(started.result.content));
console.info(`Started ${started.task.taskId}`);

const done = await tasks.waitFor(started.task.taskId, {
  onUpdate: async (task) => {
    if (task.statusMessage) console.info(`Waits: ${task.statusMessage}`);
    if (task.status !== "input_required") return;
    for (const [id, question] of Object.entries(task.inputRequests)) {
      console.info(`Asks: ${JSON.stringify(question.params)}`);
      // Your agent or your user decides here. `decline` turns the question down.
      await tasks.update(task.taskId, { [id]: { action: "accept", content: { name: "blue" } } });
    }
  },
});
console.info(done.status, done.status === "completed" ? JSON.stringify(done.result.structuredContent) : "");
await client.close();
