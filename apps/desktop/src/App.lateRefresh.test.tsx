/**
 * A screen's refresh callback after a workspace switch: a write a screen made
 * in the previous workspace can resolve after the person has moved on, and its
 * `onChanged` is that workspace's `refresh`. It must neither load nor paint
 * the old workspace, nor keep the new workspace's own load from landing.
 * Tasks is a stand-in that shows the list App gives it and keeps the
 * `onChanged` App handed it, per workspace.
 */
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { IssueSummary } from "./api";

const api = vi.hoisted(() => ({
  connect: vi.fn(),
  loadWorkspace: vi.fn(),
  loadWorkspaceIssues: vi.fn(),
  loadDoneIssueCount: vi.fn(),
  loadMilestones: vi.fn(),
  loadArtifacts: vi.fn(),
  loadWorkflow: vi.fn(),
  loadSkills: vi.fn(),
  loadRecentRuns: vi.fn(),
  loadOpenPullRequestCount: vi.fn(),
  savedRemote: vi.fn(),
  signOut: vi.fn(),
  gql: vi.fn(),
}));
const handed = vi.hoisted(() => ({ onChanged: new Map<string, () => void>() }));
vi.mock("./api", async (importOriginal) => ({ ...(await importOriginal<typeof import("./api")>()), ...api }));
vi.mock("./changes", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./changes")>()),
  watchWorkspace: () => () => {},
}));

vi.mock("./screens/Tasks", () => ({
  default: function TasksProbe({
    workspaceId,
    issues,
    onChanged,
  }: {
    workspaceId: string;
    issues: IssueSummary[];
    onChanged?: () => void;
  }) {
    if (onChanged && !handed.onChanged.has(workspaceId)) handed.onChanged.set(workspaceId, onChanged);
    return <div data-testid="screen-tasks" data-issues={issues.map((issue) => issue.id).join(",")} />;
  },
}));
vi.mock("./screens/Milestones", async () => ({ default: (await import("./test/screenStubs")).creating("milestones") }));
vi.mock("./screens/Misc", async () => {
  const { stub, creating } = await import("./test/screenStubs");
  return { Projects: creating("projects"), Activity: stub("activity") };
});
vi.mock("./screens/Inbox", async () => ({ default: (await import("./test/screenStubs")).stub("inbox") }));
vi.mock("./screens/Artifacts", async () => ({ default: (await import("./test/screenStubs")).stub("artifacts") }));
vi.mock("./screens/Agents", async () => ({ default: (await import("./test/screenStubs")).stub("agents") }));
vi.mock("./screens/Skills", async () => ({ default: (await import("./test/screenStubs")).stub("skills") }));
vi.mock("./screens/Routines", async () => ({ default: (await import("./test/screenStubs")).stub("routines") }));
vi.mock("./screens/Workflow", async () => ({ default: (await import("./test/screenStubs")).stub("workflow") }));
vi.mock("./screens/Connectors", async () => ({ Connectors: (await import("./test/screenStubs")).stub("connectors") }));
vi.mock("./screens/Cost", async () => ({ default: (await import("./test/screenStubs")).stub("cost") }));
vi.mock("./screens/PullRequests", async () => ({ default: (await import("./test/screenStubs")).stub("prs") }));
vi.mock("./screens/Connect", async () => ({ default: (await import("./test/screenStubs")).stub("connect") }));
vi.mock("./screens/Settings", async () => ({ default: (await import("./test/screenStubs")).stub("settings") }));
vi.mock("./screens/CreateWorkspace", async () => ({ default: (await import("./test/screenStubs")).stub("create-workspace") }));
vi.mock("./screens/Lumi", async () => ({ default: (await import("./test/screenStubs")).LumiStub }));
vi.mock("./components/NewTaskDialog", async () => ({ default: (await import("./test/screenStubs")).stub("new-task") }));
vi.mock("./components/NewArtifactDialog", async () => ({ default: (await import("./test/screenStubs")).stub("new-artifact") }));
vi.mock("./components/WorkspaceMenu", () => ({
  default: function SwitchProbe({ onSwitch }: { onSwitch: (id: string) => void }) {
    return (
      <button type="button" onClick={() => onSwitch("w2")}>
        Switch to w2
      </button>
    );
  },
}));

import App from "./App";

const w1 = { id: "w1", name: "Acme", slug: "acme", defaultPrefix: "HUL", lumiHarness: null, lumiModel: null };
const w2 = { id: "w2", name: "Beta", slug: "beta", defaultPrefix: "BET", lumiHarness: null, lumiModel: null };
const task = (id: string) => ({ id }) as unknown as IssueSummary;
const ISSUES: Record<string, IssueSummary[]> = { w1: [task("t1")], w2: [task("t2")] };

function primeApi() {
  api.connect.mockResolvedValue({ url: "http://localhost", token: "t" });
  api.loadWorkspace.mockImplementation(async (id?: string | null) => {
    const workspace = id === "w2" ? w2 : w1;
    return { workspaces: [w1, w2], workspace, projects: [], agents: [] };
  });
  api.loadWorkspaceIssues.mockImplementation(async (id: string) => ISSUES[id]);
  api.loadDoneIssueCount.mockResolvedValue(0);
  api.loadMilestones.mockResolvedValue([]);
  api.loadArtifacts.mockResolvedValue([]);
  api.loadWorkflow.mockResolvedValue({ source: "", updatedAt: null, sections: [], errors: [] });
  api.loadSkills.mockResolvedValue([]);
  api.loadRecentRuns.mockResolvedValue([]);
  api.loadOpenPullRequestCount.mockResolvedValue(0);
  api.savedRemote.mockReturnValue(null);
  api.signOut.mockResolvedValue(undefined);
  api.gql.mockResolvedValue({});
}

async function openOnW1() {
  render(<App />);
  const probe = await screen.findByTestId("screen-tasks");
  await waitFor(() => expect(probe.dataset.issues).toBe("t1"));
}

async function switchToW2() {
  fireEvent.click(screen.getByTitle("Switch workspace"));
  fireEvent.click(screen.getByText("Switch to w2"));
  await screen.findByTestId("screen-tasks");
  await waitFor(() => expect(api.loadWorkspace).toHaveBeenCalledWith("w2"));
}

const shownIssues = () => screen.getByTestId("screen-tasks").dataset.issues;

beforeEach(() => {
  localStorage.clear();
  for (const mock of Object.values(api)) mock.mockReset();
  handed.onChanged.clear();
  primeApi();
});

describe("a refresh callback from the previous workspace", () => {
  it("a refresh from the previous workspace asks the server for nothing", async () => {
    await openOnW1();
    await switchToW2();
    await waitFor(() => expect(shownIssues()).toBe("t2"));
    api.loadWorkspaceIssues.mockClear();
    await act(async () => handed.onChanged.get("w1")?.());
    await act(() => new Promise((done) => setTimeout(done, 50)));
    expect(api.loadWorkspaceIssues).not.toHaveBeenCalledWith("w1", expect.anything());
    expect(shownIssues()).toBe("t2");
  });

  it("a refresh from the previous workspace does not keep the new workspace's list from landing", async () => {
    await openOnW1();
    let landW2: (list: IssueSummary[]) => void = () => {};
    api.loadWorkspaceIssues.mockImplementation((id: string) =>
      id === "w2" ? new Promise<IssueSummary[]>((done) => (landW2 = done)) : Promise.resolve(ISSUES[id]),
    );
    await switchToW2();
    await waitFor(() => expect(api.loadWorkspaceIssues).toHaveBeenCalledWith("w2", expect.anything()));
    await act(async () => handed.onChanged.get("w1")?.());
    await act(async () => landW2(ISSUES.w2));
    await waitFor(() => expect(shownIssues()).toBe("t2"));
  });

  it("a refresh from the workspace on screen still reloads", async () => {
    await openOnW1();
    api.loadWorkspaceIssues.mockClear();
    await act(async () => handed.onChanged.get("w1")?.());
    expect(api.loadWorkspaceIssues).toHaveBeenCalledWith("w1", expect.anything());
  });
});
