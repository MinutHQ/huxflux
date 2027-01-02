// A Modal on this computer, which starts real processes. It has only what Modal's published protocol says.
import { spawn } from "node:child_process";
import { cpSync, existsSync, lstatSync, mkdirSync, rmSync } from "node:fs";
import http from "node:http";
import { createRequire } from "node:module";
import net from "node:net";
import { join } from "node:path";

const [plugin, images, homes] = process.argv.slice(2);
// The plugin's own packages.
const load = createRequire(join(plugin, "package.json"));
const grpc = load("@grpc/grpc-js");
const { parse } = load("protobufjs");

const { root } = parse(`syntax = "proto3";
message Empty {}
message App { string app_name = 1; string environment_name = 2; int32 object_creation_type = 3; }
message AppMade { string app_id = 1; }
message Environment { string deployment_name = 1; }
message EnvironmentMade { string environment_id = 1; Metadata metadata = 2; }
message Metadata { string name = 1; Settings settings = 2; }
message Settings { string image_builder_version = 1; }
message Tagged { string tag = 1; string environment_name = 2; }
message Image { repeated string dockerfile_commands = 6; }
message Build { Image image = 2; string app_id = 4; string builder_version = 9; }
message Built { string image_id = 1; Result result = 2; }
message Result { int32 status = 1; string exception = 2; int32 exitcode = 3; }
message Token { string token = 1; }
message Access { string jwt = 1; string url = 2; }
message Contents { map<string, string> contents = 1; }
message Source { oneof source { string secret_id = 1; Contents env = 2; } }
message Tag { string tag_name = 1; string tag_value = 2; }
message Ip { repeated string cidrs = 3; }
message Tls { repeated string domains = 3; }
message Header { oneof secret { string secret_id = 1; string ephemeral_secret_ref = 3; } map<string, string> headers = 2; }
message Https { repeated string domains = 3; repeated Header header_replacements = 10; }
message Redirect { Empty block = 1; }
message Any { Redirect redirect = 20; }
message Route { oneof route { Ip ip = 1; Tls tls = 2; Https https = 3; Any any = 4; } }
message Decryption { bool allowed = 1; }
message Policy { Decryption tls_decryption = 1; repeated Route routes = 2; }
message Definition {
  repeated string entrypoint_args = 1; string image_id = 3; uint32 timeout_secs = 7; optional string name = 30;
  Contents environment_variables = 40; map<string, string> experimental_options_v2 = 41; optional Policy outbound_policy = 44;
}
message Create {
  string app_id = 1; Definition definition = 2; repeated Tag tags = 4; repeated Source secret_sources = 6;
  map<string, Contents> outbound_policy_ephemeral_secrets = 7;
}
message Created { string sandbox_id = 1; string task_id = 3; Access command_router_access = 5; }
message Named { string name = 1; string app_name = 2; bool include_terminated = 4; }
message Publish { string image_id = 1; string tag = 2; }
message OneImage { string image_id = 1; }
message Unhappy { int32 error_code = 1; string message = 2; }
message Left { oneof outcome { OneImage success = 1; Empty pending = 2; Unhappy error = 3; } }
message NamedBefore { string sandbox_name = 1; string app_name = 3; }
message Info { string id = 1; string app_id = 5; }
message Entry { Info sandbox = 1; }
message Page { string app_id = 1; repeated Tag tags = 2; string page_token = 4; }
message Pages { repeated Entry sandboxes = 1; string next_page_token = 2; }
message One { string sandbox_id = 1; }
message Wait { string sandbox_id = 1; float timeout = 2; }
message Waited { Result result = 1; }
message Tags { repeated Tag tags = 1; }
message SetTags { string sandbox_id = 2; repeated Tag tags = 3; }
message SetPolicy { string sandbox_id = 1; Policy outbound_policy = 2; map<string, Contents> outbound_policy_ephemeral_secrets = 3; }
message Status { int32 state = 1; string state_str = 2; optional int32 exit_code = 7; optional string message = 8; bool is_running = 12; }
message Said { Status status = 1; }`);

const TOKEN = { id: "ak-mine", secret: "as-secret" };
const { NOT_FOUND, ALREADY_EXISTS, INVALID_ARGUMENT, UNAUTHENTICATED, UNAVAILABLE } = grpc.status;
const [READY, TERMINATED] = [4, 6];
const [SUCCESS, FAILURE, KILLED] = [1, 2, 3];

const state = { sandboxes: [], requests: [], faults: [], router: 0, slowEnd: 0, filters: true };
// `left` maps images of what sandboxes left to whether they are still there. `loses` makes the next ones fail.
Object.assign(state, { left: {}, names: {}, slowFiles: 0, loses: 0 });
const folderOf = (image) => join(homes, `left-${image}`);
const refuse = (code, details) => Object.assign(new Error(details), { code, details });
const one = (id) => state.sandboxes.find((sandbox) => sandbox.id === id) ?? fail(NOT_FOUND, "There is no such sandbox.");
const fail = (code, details) => {
  throw refuse(code, details);
};
const byName = ({ name, includeTerminated }) => {
  const all = state.sandboxes.filter((sandbox) => sandbox.name === name);
  const running = all.find(({ code }) => code === null);
  return running ?? (includeTerminated ? all.at(-1) : undefined) ?? fail(NOT_FOUND, "No such name.");
};
const plain = (contents) => Object.fromEntries(Object.entries(contents).map(([name, { contents: of }]) => [name, of]));

function create({ definition, tags, secretSources, outboundPolicyEphemeralSecrets: secrets }) {
  const { name, imageId, entrypointArgs, timeoutSecs, outboundPolicy } = definition;
  if (state.sandboxes.some((other) => other.name === name && other.code === null)) fail(ALREADY_EXISTS, "It is taken.");
  const from = Object.hasOwn(state.left, imageId) ? state.left[imageId] : { image: imageId, isThere: true };
  if (!from.isThere) fail(NOT_FOUND, "There is no such image.");
  // Always the same place for one name, as inside of a real one.
  const home = join(homes, `home-${name.slice(-12)}`);
  rmSync(home, { recursive: true, force: true });
  if (from.image === imageId) mkdirSync(home);
  else cpSync(folderOf(imageId), home, { recursive: true, verbatimSymlinks: true });
  const environment = Object.assign({}, ...secretSources.map(({ env }) => env.contents));
  const made = { id: `sb-v2-${state.sandboxes.length}`, name, tags, home, environment, timeoutSecs, code: null };
  Object.assign(made, { image: imageId, keeps: definition.experimentalOptionsV2.enable_exit_snapshot === "true", policy: outboundPolicy, secrets: plain(secrets), ending: 0 });
  const env = { PATH: `${join(images, from.image)}:/usr/bin:/bin`, HOME: home, ...environment };
  // In a group, so that all of it ends together.
  const options = { cwd: home, env, stdio: "ignore", detached: true };
  const process = spawn(entrypointArgs[0], entrypointArgs.slice(1), options);
  Object.defineProperty(made, "process", { value: process });
  process.on("exit", (code) => {
    made.code ??= code ?? 137;
    if (made.keeps) leave(made, from.image);
  });
  state.sandboxes.push(made);
  return { sandboxId: made.id, taskId: "ta-1", commandRouterAccess: { jwt: "a.b.c", url: router } };
}

/** What Modal calls an exit snapshot. */
function leave(sandbox, image) {
  // Whatever else it started ends a moment later.
  end(sandbox);
  if (state.loses > 0) return void ((state.loses -= 1), (sandbox.left = "lost"));
  sandbox.left = `im-${Object.keys(state.left).length}`;
  const filter = (path) => !lstatSync(path).isSocket();
  cpSync(sandbox.home, folderOf(sandbox.left), { recursive: true, verbatimSymlinks: true, filter });
  state.left[sandbox.left] = { image, isThere: true };
}

function files({ sandboxId }) {
  const { keeps, left } = one(sandboxId);
  if (!keeps) fail(INVALID_ARGUMENT, "Exit snapshots were not enabled.");
  if (!left || state.slowFiles-- > 0) return { pending: {} };
  return left === "lost" ? { error: { errorCode: 3, message: "It was killed." } } : { success: { imageId: left } };
}

function drop({ imageId }) {
  if (!state.left[imageId]?.isThere) fail(NOT_FOUND, "There is no such image.");
  state.left[imageId].isThere = false;
  rmSync(folderOf(imageId), { recursive: true });
  return {};
}

/** Whether the name of a deleted image is still found isn't known, so this is the harder case. */
function named({ tag }) {
  const folder = tag.replaceAll(/[/:]/g, "_");
  if (state.names[tag]) return { imageId: state.names[tag] };
  return existsSync(join(images, folder)) ? { imageId: folder } : fail(NOT_FOUND, "There is no such name.");
}

function end(sandbox) {
  try {
    process.kill(-sandbox.process.pid, "SIGKILL");
  } catch {
    // It has ended already.
  }
}

/** Two at a time, so that a list is seldom complete at once. */
function list({ tags, pageToken }) {
  const fits = ({ tags: own, code }) =>
    code === null && (!state.filters || tags.every((tag) => own.some((has) => has.tagName === tag.tagName && has.tagValue === tag.tagValue)));
  const from = Number(pageToken || 0);
  const all = state.sandboxes.filter(fits);
  const sandboxes = all.slice(from, from + 2).map(({ id }) => ({ sandbox: { id, appId: "ap-1" } }));
  return { sandboxes, nextPageToken: from + 2 < all.length ? `${from + 2}` : "" };
}

function build({ image }) {
  const folder = image.dockerfileCommands[0].replace("FROM ", "").replaceAll(/[/:]/g, "_");
  if (existsSync(join(images, folder))) return { imageId: folder, result: { status: SUCCESS } };
  return { imageId: folder, result: { status: FAILURE, exception: "There is no such image." } };
}

function waited({ sandboxId }) {
  const sandbox = one(sandboxId);
  if (sandbox.code === null || sandbox.ending-- > 0) return {};
  return { result: { status: KILLED, exitcode: sandbox.code } };
}

function status({ sandboxId }) {
  const { code } = one(sandboxId);
  if (code === null) return { status: { state: READY, stateStr: "ready", isRunning: true } };
  return { status: { state: TERMINATED, stateStr: "terminated", exitCode: code, isRunning: false } };
}

const calls = {
  AuthTokenGet: ["Empty", "Token", () => ({ token: "e30.e30.e30" })],
  AppGetOrCreate: ["App", "AppMade", () => ({ appId: "ap-1" })],
  EnvironmentGetOrCreate: [
    "Environment",
    "EnvironmentMade",
    () => ({ environmentId: "en-1", metadata: { name: "main", settings: { imageBuilderVersion: "2025.06" } } }),
  ],
  ImageGetOrCreate: ["Build", "Built", build],
  ImageGetByTag: ["Tagged", "Built", named],
  ImagePublish: ["Publish", "Empty", ({ imageId, tag }) => ((state.names[tag] = imageId), {})],
  ImageDelete: ["OneImage", "Empty", drop],
  SandboxGetExitSnapshotV2: ["Wait", "Left", files],
  SandboxCreateV2: ["Create", "Created", create],
  SandboxGetByName: ["Named", "Entry", (asked) => ({ sandbox: { sandbox: { id: byName(asked).id } } }), "Holder"],
  SandboxGetFromName: ["NamedBefore", "Created", () => fail(NOT_FOUND, "No such name.")],
  SandboxListPage: ["Page", "Pages", list],
  SandboxTagsGetV2: ["One", "Tags", ({ sandboxId }) => ({ tags: one(sandboxId).tags })],
  SandboxTagsSetV2: ["SetTags", "Empty", ({ sandboxId, tags }) => ((one(sandboxId).tags = tags), {})],
  SandboxTerminateV2: [
    "One",
    "Empty",
    ({ sandboxId }) => {
      const sandbox = one(sandboxId);
      sandbox.ending = state.slowEnd;
      end(sandbox);
      return {};
    },
  ],
  SandboxWaitV2: ["Wait", "Waited", waited],
  SandboxGetStatus: ["One", "Said", status],
  SandboxSetOutboundPolicyV2: [
    "SetPolicy",
    "Empty",
    ({ sandboxId, outboundPolicy: policy, outboundPolicyEphemeralSecrets: secrets }) =>
      Object.assign(one(sandboxId), { policy, secrets: plain(secrets) }) && {},
  ],
};
parse("syntax = \"proto3\"; message Holder { Entry sandbox = 1; }", root);

const definition = {};
const handlers = {};
for (const [name, [asked, said, work, instead]] of Object.entries(calls)) {
  const [ask, answer] = [root.lookupType(asked), root.lookupType(instead ?? said)];
  definition[name] = {
    path: `/modal.client.ModalClient/${name}`,
    requestStream: false,
    responseStream: false,
    requestSerialize: (value) => Buffer.from(ask.encode(value).finish()),
    requestDeserialize: (bytes) => ask.toObject(ask.decode(bytes), { defaults: true, arrays: true, objects: true }),
    responseSerialize: (value) => Buffer.from(answer.encode(answer.fromObject(value)).finish()),
    responseDeserialize: (bytes) => answer.decode(bytes),
  };
  handlers[name] = ({ request, metadata }, reply) => {
    state.requests.push(name);
    const [id, secret] = ["id", "secret"].map((part) => metadata.get(`x-modal-token-${part}`)[0]);
    if (id !== TOKEN.id || secret !== TOKEN.secret) return reply(refuse(UNAUTHENTICATED, "The token is invalid."));
    const at = state.faults.findIndex(({ call }) => call === name);
    const fault = at < 0 ? undefined : state.faults.splice(at, 1)[0];
    if (fault?.kind === "silent") return undefined;
    if (fault?.kind === "refused") return reply(refuse(fault.code, "Something is wrong."));
    try {
      const done = work(request);
      return fault?.kind === "lost" ? reply(refuse(UNAVAILABLE, "The answer was lost.")) : reply(null, done);
    } catch (error) {
      return reply(error.code === undefined ? refuse(grpc.status.UNIMPLEMENTED, String(error.stack)) : error);
    }
  };
}

const listening = (server) =>
  new Promise((done) => server.listen(0, "127.0.0.1", () => done(`127.0.0.1:${server.address().port}`)));

/** Where Modal's functions for files and commands would go. Nothing may ever ask here. */
const router = `https://${await listening(net.createServer((socket) => (state.router += 1) && socket.destroy()))}`;

const control = http.createServer(async (request, answer) => {
  let body = "";
  for await (const part of request) body += part;
  // Whatever the test gives is changed, and all that is known comes back.
  const { marks = {}, ends = [], ...change } = body ? JSON.parse(body) : {};
  Object.assign(state, change);
  ends.forEach((at) => end(state.sandboxes[at]));
  for (const [at, mark] of Object.entries(marks)) {
    state.sandboxes[at].tags = [{ tagName: "mark", tagValue: mark }, { tagName: "id", tagValue: "theirs" }];
  }
  answer.setHeader("content-type", "application/json").end(JSON.stringify(state));
});

const server = new grpc.Server();
server.addService(definition, handlers);
const place = await new Promise((done, broken) =>
  server.bindAsync("127.0.0.1:0", grpc.ServerCredentials.createInsecure(), (error, port) =>
    error ? broken(error) : done(`http://127.0.0.1:${port}`),
  ),
);
process.stdout.write(`${JSON.stringify({ address: place, control: `http://${await listening(control)}` })}\n`);

// The test holds the input open.
process.stdin.resume().on("end", () => {
  state.sandboxes.forEach(end);
  rmSync(homes, { recursive: true, force: true });
  process.exit(0);
});
