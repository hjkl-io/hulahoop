import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import * as api from "./api";

// Contract: the projects query reads each repository's sync mode and what
// stands in its way; the mode is set by its own mutation; creating a project
// answers the ids its repositories got, so their modes can be set after it.

let bodies: { query: string; variables: Record<string, unknown> }[] = [];

beforeEach(() => {
  bodies = [];
  localStorage.setItem("hulahoop.url", "http://127.0.0.1:7777");
  localStorage.setItem("hulahoop.token", "secret");
  vi.stubGlobal(
    "fetch",
    vi.fn(async (_url: string, init: RequestInit) => {
      bodies.push(JSON.parse(String(init.body)));
      const data = {
        setRepoIssueSync: { id: "r1" },
        createProject: { id: "p9", repos: [{ id: "r9", name: "web" }] },
        workspaces: [{ id: "w1", name: "Acme", slug: "acme", defaultPrefix: "HUL", lumiHarness: null, lumiModel: null }],
        projects: [],
        agents: [],
      };
      return new Response(JSON.stringify({ data }), { status: 200 });
    }),
  );
});

afterEach(() => vi.unstubAllGlobals());

describe("issue sync in the api", () => {
  it("sets a repository's mode with setRepoIssueSync", async () => {
    await api.setRepoIssueSync("r1", "inbound");
    expect(bodies).toHaveLength(1);
    expect(bodies[0].query).toMatch(/\$id:\s*UUID!/);
    expect(bodies[0].query).toMatch(/setRepoIssueSync\(id:\s*\$id,\s*mode:\s*\$mode\)/);
    expect(bodies[0].variables).toEqual({ id: "r1", mode: "inbound" });
  });

  it("answers a new project's repositories and sends no mode with them", async () => {
    const web = { name: "web", remoteUrl: "/srv/web", baseBookmark: "main", description: "", issueSync: "inbound" };
    const made = await api.createProject("w1", { name: "Shop", prefix: "SHP", color: "#2f7ad8", repos: [web] });
    expect(made).toEqual({ id: "p9", repos: [{ id: "r9", name: "web" }] });
    expect(bodies[0].query).toMatch(/repos\s*\{\s*id\s+name\s*\}/);
    expect(bodies[0].variables.repos).toEqual([{ name: "web", remoteUrl: "/srv/web", baseBookmark: "main" }]);
  });

  it("reads each repository's mode, its problem and the problem's kind", async () => {
    await api.loadWorkspace("w1").catch(() => undefined);
    const projects = bodies.find((body) => body.query.includes("projects(workspaceId"));
    expect(projects, "the projects query was sent").toBeDefined();
    const repos = projects!.query.slice(projects!.query.indexOf("repos {"));
    expect(repos).toMatch(/\bissueSync\b/);
    expect(repos).toMatch(/\bissueSyncProblem\b/);
    expect(repos).toMatch(/\bissueSyncProblemKind\b/);
  });
});
