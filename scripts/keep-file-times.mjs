// Cargo builds everything again whose files are newer than the last build, and a checkout makes all files new.
// `save` writes down when each file was written, and `restore` gives those times back to files with the same content.
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, statSync, utimesSync, writeFileSync } from "node:fs";

const kept = "target/file-times.json";

/** The hash that Git has for the content of each file. */
function hashes() {
  const listed = execFileSync("git", ["ls-files", "-sz"], { encoding: "utf8", maxBuffer: 1 << 28 });
  const files = listed.split("\0").filter((line) => line.startsWith("100"));
  return files.map((line) => [line.slice(line.indexOf("\t") + 1), line.split(" ")[1]]);
}

if (process.argv[2] === "save") {
  const times = hashes().map(([path, hash]) => [path, [hash, statSync(path).mtimeMs / 1000]]);
  writeFileSync(kept, JSON.stringify(Object.fromEntries(times)));
} else if (existsSync(kept)) {
  const before = JSON.parse(readFileSync(kept, "utf8"));
  const same = hashes().filter(([path, hash]) => before[path]?.[0] === hash);
  for (const [path] of same) utimesSync(path, before[path][1], before[path][1]);
  console.info(`${same.length} files are as in the last build`);
}
