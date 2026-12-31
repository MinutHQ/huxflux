// Turns the hub's limits into Vercel's, which holds them outside of the sandbox.
import type { Order } from "./huxflux.ts";

interface Rule {
  transform: { headers: Record<string, string> }[];
}

export type Policy = { mode: "allow-all" | "deny-all" } | { allow: Record<string, Rule[]> };

/** Vercel knows only names, without ports. The hub refuses a profile that needs more. */
function withoutPort(host: string): string {
  return host.replace(/:\d+$/, "");
}

/** `api.example.com` before `*.example.com` before `*`, because the first one that fits may count. */
function byDetail(one: string, other: string): number {
  return Number(one.startsWith("*")) - Number(other.startsWith("*")) || other.length - one.length;
}

/** Whether every name that fits `other` also fits `one`. */
function covers(one: string, other: string): boolean {
  return one === other || (one.startsWith("*") && other.endsWith(one.slice(1)));
}

export function policy({ network, credentials }: Order): Policy {
  if (network === null && credentials.length === 0) return { mode: "allow-all" };
  const open = network?.map(withoutPort) ?? ["*"];
  const known = credentials.map((one) => ({ ...one, hosts: one.hosts.map(withoutPort) }));
  // A credential opens nothing. Without its host in the network, it isn't used.
  const named = known.flatMap(({ hosts }) => hosts).filter((host) => open.some((one) => covers(one, host)));
  const hosts = [...new Set([...open, ...named])].sort(byDetail);
  if (hosts.length === 0) return { mode: "deny-all" };
  const allow = hosts.map((host): [string, Rule[]] => {
    const fitting = known.filter((one) => one.hosts.some((name) => covers(name, host)));
    const headers = Object.fromEntries(fitting.map(({ header, value }) => [header, value]));
    return [host, fitting.length > 0 ? [{ transform: [{ headers }] }] : []];
  });
  return { allow: Object.fromEntries(allow) };
}
