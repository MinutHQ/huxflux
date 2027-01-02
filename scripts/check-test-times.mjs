// Fails when the tests of the new server get slow, and lists the slowest.
// Usage: node scripts/check-test-times.mjs <longest test> <all tests>, both in seconds.
import { readFileSync } from "node:fs";

const [longest, all] = process.argv.slice(2).map(Number);
if (!(longest > 0 && all > 0)) throw new Error("Say how many seconds one test and all tests may take.");

const report = readFileSync("target/nextest/default/junit.xml", "utf8");
const took = Number(report.match(/<testsuites [^>]*\btime="([\d.]+)"/)?.[1]);
const tests = [...report.matchAll(/<testcase ([^>]*)>/g)].map(([, about]) => ({
  name: `${about.match(/\bclassname="([^"]*)"/)?.[1]} ${about.match(/\bname="([^"]*)"/)?.[1]}`,
  seconds: Number(about.match(/\btime="([\d.]+)"/)?.[1]),
}));
if (!(took > 0) || tests.length < 1000 || tests.some((test) => !(test.seconds >= 0))) {
  throw new Error("The report of the tests can't be read.");
}
tests.sort((a, b) => b.seconds - a.seconds);

console.info(`${tests.length} tests took ${took.toFixed(0)} s, of at most ${all} s. The slowest:`);
for (const { name, seconds } of tests.slice(0, 15)) console.info(`${seconds.toFixed(1).padStart(6)} s  ${name}`);

const slow = tests.filter((test) => test.seconds > longest);
for (const { name, seconds } of slow) {
  console.error(`::error::${name} took ${seconds.toFixed(1)} s. One test may take ${longest} s.`);
}
if (took > all) console.error(`::error::All tests took ${took.toFixed(0)} s. They may take ${all} s.`);
if (slow.length > 0 || took > all) process.exitCode = 1;
