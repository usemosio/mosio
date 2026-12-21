import { HostClient } from "../state/host-client.ts";
import { connectLocal } from "../state/runtimes.ts";
import type { StudioHost } from "./types.ts";

/** Today's behavior: the Studio host process (`server/`) next to the page, a WebSocket bridge per project. */
export function createLocalHost(token: string): StudioHost {
  const client = new HostClient(token);
  return {
    kind: "local",
    caps: { openFolder: true, serverInspection: true, serverStills: true },
    lifecycle: client,
    connect: connectLocal,
    focus: (u) => client.focus(u),
  };
}
