// Turns the hub's limits into Modal's, which holds them outside of the sandbox.
import { isIP } from "node:net";

import { OutboundPolicy, OutboundRoute, type ModalClient } from "modal";

import type { Order } from "./huxflux.ts";
import { Problem } from "./problems.ts";

type Limits = Pick<Order, "network" | "credentials">;

/** Modal opens names only for HTTPS at its usual port. */
function named(host: string): string {
  const port = /:(\d+)$/.exec(host)?.[1] ?? "443";
  const name = host.replace(/:\d+$/, "").replace(/^\[|\]$/g, "");
  if (port !== "443" && !isIP(name)) throw new Problem(`Modal opens only port 443, so ${host} can't be reached.`);
  return name;
}

/** `api.example.com` before `*.example.com` before `*`, because the first one that fits counts. */
function byDetail(one: string, other: string): number {
  return Number(one.startsWith("*")) - Number(other.startsWith("*")) || other.length - one.length;
}

/** Whether every name that fits `other` also fits `one`. */
function covers(one: string, other: string): boolean {
  return one === other || (one.startsWith("*") && other.endsWith(one.slice(1)));
}

export async function policy(modal: ModalClient, { network, credentials }: Limits): Promise<OutboundPolicy> {
  const open = network?.map(named) ?? ["*"];
  const known = credentials.map((one) => ({ ...one, hosts: one.hosts.map(named) }));
  // A credential opens nothing. Without its host in the network, it isn't used.
  const theirs = known.flatMap(({ hosts }) => hosts).filter((host) => open.some((one) => covers(one, host)));
  const routes: OutboundRoute[] = [];
  for (const host of [...new Set([...open, ...theirs])].sort(byDetail)) {
    const fitting = known.filter((one) => one.hosts.some((name) => covers(name, host)));
    // A header can be set only once. The last one counts, whatever its case.
    const headers = new Map(fitting.map((one) => [one.header.toLowerCase(), one]));
    if (headers.size > 0) {
      const headerReplacements = [];
      for (const { header, value } of headers.values()) {
        // Sent along, but never saved by Modal and never inside the sandbox.
        const secret = await modal.secrets.fromObject({ VALUE: value });
        headerReplacements.push({ secret, headers: { [header]: "$VALUE" } });
      }
      routes.push(OutboundRoute.https({ domains: [host], headerReplacements }));
    } else if (isIP(host)) {
      routes.push(OutboundRoute.ip({ cidrs: [`${host}/${isIP(host) === 4 ? 32 : 128}`] }));
    } else if (network !== null) {
      routes.push(OutboundRoute.tls({ domains: [host] }));
    }
  }
  const rest = network === null ? OutboundRoute.any() : OutboundRoute.any().block();
  // Fixed when a sandbox is made, and needed as soon as it gets its first credential. It reads nothing by itself.
  return new OutboundPolicy({ allowTlsDecryption: true, routes: [...routes, rest] });
}
