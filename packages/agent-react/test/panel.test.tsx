// @vitest-environment jsdom
import { createMockHost } from "@mosio/agent-protocol";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { AgentPanel, Markdown, createStaticContext } from "../src/index.ts";

afterEach(cleanup);

async function setup(prompt: string) {
  const host = createMockHost({ stepMs: 0 });
  const s = await host.createSession("mock", "test");
  const ctx = createStaticContext({ selection: { schema: "mosio.selection/1", element_id: "kompresor/caption-02", frame: 282, mapping: "element" }, fps: 30 });
  const utils = render(<AgentPanel host={host} sessionId={s.id} contextSource={ctx} />);
  await screen.findByText("caption-02 · 09:12");
  const box = screen.getByLabelText("Message the agent");
  fireEvent.change(box, { target: { value: prompt } });
  await act(async () => {
    fireEvent.click(screen.getByTestId("send"));
  });
  return { host, s, ...utils };
}

describe("AgentPanel", () => {
  it("sends with context chips, streams the answer and shows a refinement artifact (Direct)", async () => {
    const { container } = await setup("Caption ini ketutup UI Reels. Naikkan semua caption ke dalam safe zone.");
    await waitFor(() => expect(container.querySelector('[data-testid="agent-turn"][data-stop="end_turn"]')).not.toBeNull());
    expect(screen.getByTestId("user-turn").textContent).toContain("caption-02 · 09:12");
    expect(screen.getByText(/Ada tiga cara yang aman/)).toBeTruthy();
    const card = screen.getByTestId("artifact-scene-alternatives");
    expect(card.textContent).toContain("Raise + 52 px");
    expect(screen.getByTestId("agent-status").textContent).toBe("Your turn");
    // steps disclosure expands into tool calls
    fireEvent.click(screen.getByText(/Read 2 items/));
    expect(screen.getAllByTestId("tool-call").length).toBe(2);
  });

  it("shows a pending revision and applies it on approval (Review)", async () => {
    await setup("Pakai opsi A.");
    const card = await screen.findByTestId("revision-proposal");
    expect(card.dataset.status).toBe("pending");
    expect(card.textContent).toContain("3 changes pending");
    // every file is listed, code changes and risky additions are flagged, the digest is shown.
    expect(screen.getAllByTestId("proposal-file").map((f) => f.textContent)).toEqual([expect.stringContaining("scenes/kompresor.html"), expect.stringContaining("shared/brand.css")]);
    expect(screen.getByTestId("proposal-flag").textContent).toBe("remote URL");
    expect(screen.getByTestId("proposal-risk")).toBeTruthy();
    expect(screen.getByTestId("proposal-digest").textContent).toBe("b2c3d4e5");
    expect(screen.getByTestId("agent-status").textContent).toBe("In review");
    await act(async () => fireEvent.click(screen.getByText("Approve")));
    await waitFor(() => expect(screen.getByTestId("revision-proposal").dataset.status).toBe("applied"));
  });

  it("asks for permission and can stop the turn", async () => {
    await setup("export the video");
    const req = await screen.findByTestId("permission-request");
    expect(req.textContent).toContain("Render");
    expect(screen.getByTestId("agent-status").textContent).toBe("Needs approval");
    await act(async () => fireEvent.click(screen.getByTestId("stop")));
    await waitFor(() => expect(screen.getByTestId("permission-request").dataset.outcome).toBe("cancelled"));
  });

  it("offers retry after a provider failure", async () => {
    await setup("crash please");
    const err = await screen.findByTestId("error-recovery");
    expect(err.dataset.code).toBe("E_PROVIDER_EXITED");
    expect(screen.getByText("Retry")).toBeTruthy();
  });
});

describe("Markdown sanitising", () => {
  it("never renders raw HTML, script URLs or remote images", () => {
    const { container } = render(<Markdown text={'Hi <script>alert(1)</script><img src=x onerror=alert(1)> [x](javascript:alert(1)) [ok](https://mosio.dev) ![t](https://tracker.example/p.png)'} />);
    expect(container.querySelector("script")).toBeNull();
    expect(container.querySelector("img")).toBeNull();
    const links = [...container.querySelectorAll("a")];
    expect(links.map((a) => a.getAttribute("href"))).toEqual(["https://mosio.dev/"]);
    expect(links[0]!.getAttribute("rel")).toContain("noopener");
    expect(container.innerHTML).not.toContain("onerror");
    expect(container.textContent).toContain("[t]");
  });
});
