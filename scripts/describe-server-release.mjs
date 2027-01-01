// Writes what the new server's installer and updates read: one version, and what each kind of computer downloads.
//
//   node scripts/describe-server-release.mjs <version> <folder with archives> [address of today's releases]
//
// An archive is called huxflux-<version>-<system>-<processor>.tar.gz. A stable version is also the newest beta version,
// unless a later one is being tried out there.
import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [version, folder, place] = process.argv.slice(2);
const VERSION = /^(\d+)\.(\d+)\.(\d+)(?:-beta\.(\d+))?$/;
const TARGETS = ["linux-aarch64", "linux-x86_64", "macos-aarch64", "macos-x86_64"];

function fail(problem) {
  console.error(problem);
  process.exit(1);
}

function parts(text) {
  const found = VERSION.exec(text) ?? fail(`${text} is not a version such as 1.2.3 or 1.2.3-beta.4`);
  // A version goes after all of its betas.
  return found.slice(1).map((part) => (part === undefined ? Infinity : Number(part)));
}

function isLater(one, other) {
  const [left, right] = [parts(one), parts(other)];
  const at = left.findIndex((part, index) => part !== right[index]);
  return at >= 0 && left[at] > right[at];
}

async function released(channel) {
  if (!place) return undefined;
  const answer = await fetch(`${place}/server-${channel}/release.json`);
  if (answer.status === 404) return undefined;
  if (!answer.ok) fail(`The releases of today can't be read: ${answer.status}`);
  return (await answer.json()).version;
}

const own = version?.includes("-") ? "beta" : "stable";
parts(version);
const before = await released(own);
if (before && !isLater(version, before)) fail(`${version} is not later than ${before}, which is released already`);

const notes = JSON.parse(readFileSync(new URL("../crates/cli/release-notes.json", import.meta.url), "utf8"));
const archives = TARGETS.map((target) => [target, `huxflux-${version}-${target}.tar.gz`]);
const there = new Set(readdirSync(folder));
const missing = archives.filter(([, name]) => !there.has(name));
if (missing.length > 0 && place) fail(`Missing: ${missing.map(([, name]) => name).join(", ")}`);

function describe(channel) {
  const described = archives.filter(([, name]) => there.has(name)).map(([target, name]) => {
    const content = readFileSync(join(folder, name));
    const sha256 = createHash("sha256").update(content).digest("hex");
    // Archives are only where their own channel is.
    const url = channel === own ? name : `../server-${own}/${name}`;
    return [target, { url, size: content.length, sha256 }];
  });
  const release = { version, channel, released_at: new Date().toISOString(), notes, programs: Object.fromEntries(described) };
  mkdirSync(join(folder, `server-${channel}`), { recursive: true });
  writeFileSync(join(folder, `server-${channel}`, "release.json"), JSON.stringify(release));
  console.info(`${version} for ${channel}`);
}

describe(own);
if (own === "stable") {
  const beta = await released("beta");
  if (!beta || isLater(version, beta)) describe("beta");
}
