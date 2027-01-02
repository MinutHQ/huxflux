// Node runs this file as it is, from version 22.18.
import { appendFile, readFile } from "node:fs/promises";
import { join } from "node:path";
import { createInterface } from "node:readline";

type Params = Record<string, unknown>;

interface Request {
  id?: number;
  method: string;
  params?: Params;
}

let file = "";

const text = (value: unknown, name: string): string => {
  if (typeof value !== "string" || value === "") throw new Error(`${name} is missing.`);
  return value;
};

const tools: Record<string, (input: Params) => Promise<string>> = {
  async notes_add(input) {
    await appendFile(file, `${JSON.stringify(text(input.text, "text"))}\n`);
    return "Saved.";
  },
  async notes_find(input) {
    const word = text(input.word, "word").toLowerCase();
    const lines = (await readFile(file, "utf8").catch(() => "")).split("\n").filter(Boolean);
    const found = lines.map((line) => String(JSON.parse(line))).filter((note) => note.toLowerCase().includes(word));
    return found.length > 0 ? found.join("\n\n") : "No note contains this.";
  },
};

const methods: Record<string, (params: Params) => Promise<unknown>> = {
  async initialize(params) {
    // The only folder where a plugin can always write.
    file = join(String(params.data), "notes.jsonl");
    return { protocol: 1, id: "example.notes" };
  },
  async "tools/call"(params) {
    const tool = Object.hasOwn(tools, String(params.name)) ? tools[String(params.name)] : undefined;
    if (!tool) throw new Error(`There is no tool ${String(params.name)}.`);
    return { text: await tool((params.arguments ?? {}) as Params) };
  },
};

const answer = async ({ id, method, params }: Request): Promise<void> => {
  if (id === undefined) return;
  let reply: object;
  try {
    const run = Object.hasOwn(methods, method) ? methods[method] : undefined;
    reply = run
      ? { result: await run(params ?? {}) }
      : { error: { code: -32601, message: `There is no method ${method}.` } };
  } catch (error) {
    reply = { error: { code: 1, message: error instanceof Error ? error.message : String(error) } };
  }
  // Only answers belong in the output. Write anything else with console.error.
  process.stdout.write(`${JSON.stringify({ jsonrpc: "2.0", id, ...reply })}\n`);
};

// Node ends by itself when the hub closes the input.
createInterface({ input: process.stdin }).on("line", (line) => void answer(JSON.parse(line) as Request));
