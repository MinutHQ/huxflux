// Gives all crates the version that is released. In the repository they have 0.0.0, which never updates itself.
import { readFileSync, writeFileSync } from "node:fs";

const version = process.argv[2] ?? "";
if (!/^\d+\.\d+\.\d+(-beta\.\d+)?$/.test(version)) {
  console.error(`${version} is not a version such as 1.2.3 or 1.2.3-beta.4`);
  process.exit(1);
}

function replace(file, pattern, text) {
  const before = readFileSync(file, "utf8");
  const after = before.replace(pattern, text);
  if (after === before) throw new Error(`${file} has no version to replace`);
  writeFileSync(file, after);
}

replace("Cargo.toml", /^version = "0\.0\.0"$/m, `version = "${version}"`);
// Only our own crates have that one.
replace("Cargo.lock", /^(name = "huxflux[^"]*"\n)version = "0\.0\.0"$/gm, `$1version = "${version}"`);
