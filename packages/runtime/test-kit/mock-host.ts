import { createMockRuntime } from "../src/mock/index.ts";
import type { ContractEnv } from "./contract.ts";

/** The in-process mock as a host: the fastest way to run the suite, and the reference for what a fake backend must do. */
export async function mockHostEnv(): Promise<ContractEnv> {
  const project = { projectId: "mock:ac-16c", name: "AC 16°C — salah kaprah" };
  const host = {
    kind: "mock",
    lifecycle: {
      info: async () => ({ templates: [], recents: [], open: [{ projectId: project.projectId, name: project.name }] }),
      open: async (dir: string) => {
        if (dir !== project.projectId) throw Object.assign(new Error(`no project ${dir}`), { code: "E_NOT_FOUND" });
        return project;
      },
    },
    connect: () => createMockRuntime({ runtimeJs: "" }),
  };
  return {
    host,
    project,
    fixture: { text: { element_id: "hook/headline", original: "" }, missing_element_id: "nope/title", unknown_project_id: "mock:nope", bad_open_dir: "mock:nope" },
  };
}
