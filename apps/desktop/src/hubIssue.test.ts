import { renderHook } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { WorkspaceChange } from "./changes";

const { useReloadOnChange } = vi.hoisted(() => ({
  useReloadOnChange: vi.fn<(reload: () => unknown, matches: (change: WorkspaceChange) => boolean, active?: boolean) => void>(),
}));
vi.mock("./changes", async (importOriginal) => ({ ...(await importOriginal<typeof import("./changes")>()), useReloadOnChange }));
vi.mock("./api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./api")>()),
  loadIssueDetail: vi.fn(() => new Promise(() => {})),
}));

import { useIssueDetail } from "./useIssueDetail";
import { useWorkspaceData } from "./useWorkspaceData";

const change = (table: string, issueId: string): WorkspaceChange => ({ tables: [table], issueIds: [issueId], runIds: [], reloadAll: false });
/** Whether the hook rendered last would reload for the change. */
const reloads = (seen: WorkspaceChange) => useReloadOnChange.mock.lastCall![1](seen);

beforeEach(() => useReloadOnChange.mockClear());

describe("a change to a task's GitHub issue", () => {
  it("reloads the open task it belongs to, and no other", () => {
    renderHook(() => useIssueDetail("i1"));
    expect(reloads(change("hub_issues", "i1"))).toBe(true);
    expect(reloads(change("hub_issues", "i2"))).toBe(false);
  });

  it("reloads the workspace's lists", () => {
    const projectFilter: string[] = [];
    const setError = vi.fn();
    renderHook(() => useWorkspaceData({ workspace: null, includeDone: false, projectFilter, setError }));
    expect(reloads(change("hub_issues", "i1"))).toBe(true);
    expect(reloads(change("run_events", "i1"))).toBe(false);
  });
});
