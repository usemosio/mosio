/**
 * A render an agent started: the host sends no progress for it (cloud `render_composition`), so its job is read until
 * it ends, for the render card and the timeline's status. One loop per job.
 */
import type { MosioClient } from "@mosio/sdk";
import type { RenderJob } from "./model.ts";
import { isTerminal } from "./model.ts";

const following = new WeakMap<MosioClient, Set<string>>();

/** read `jobId` every `pollMs` until it ends or `current()` is no longer `sdk` (the project was closed) */
export async function followRender(sdk: MosioClient, jobId: string, current: () => MosioClient | null, onJob: (j: RenderJob) => void, pollMs = 3000) {
  const set = following.get(sdk) ?? new Set<string>();
  following.set(sdk, set);
  if (set.has(jobId) || !sdk.capabilities.supports("render.start")) return;
  set.add(jobId);
  try {
    for (let i = 0; i < 600 && current() === sdk; i++) {
      const job = await sdk.render.get(jobId).catch(() => null);
      if (job && current() === sdk) {
        onJob(job);
        if (isTerminal(job.state)) return;
      }
      await new Promise((r) => setTimeout(r, pollMs));
    }
  } finally {
    set.delete(jobId);
  }
}
