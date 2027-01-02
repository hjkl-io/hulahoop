import { render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ISSUE_DETAIL_FIELDS, ISSUE_SUMMARY_FIELDS, type HubIssueRef, type Issue } from "../api";

const api = vi.hoisted(() => ({ gql: vi.fn(), updateIssue: vi.fn(), moveIssue: vi.fn() }));
vi.mock("../api", async (importOriginal) => ({ ...(await importOriginal<typeof import("../api")>()), ...api }));

import IssueDetail from "./IssueDetail";

const hub: HubIssueRef = { number: 240, url: "https://github.com/acme/web/issues/240", authorLogin: "user", createdBy: "hub" };

function show(hubIssue: HubIssueRef | null, hubIssueHint: string | null = null) {
  const issue = {
    id: "i1",
    key: "HUL-1",
    number: 1,
    projectId: null,
    milestoneId: null,
    title: "A task",
    body: "The body.",
    status: "todo",
    priority: "medium",
    dueDate: null,
    assignee: null,
    prUrl: null,
    prNumber: null,
    pinnedCommentId: null,
    blockedBy: null,
    moves: [],
    files: [],
    runs: [],
    reviews: [],
    comments: [],
    currentRun: null,
    hubIssue,
    hubIssueHint,
  } as unknown as Issue;
  const nothing = () => {};
  render(
    <IssueDetail
      issue={issue}
      draft={{}}
      onDraft={nothing}
      workspaceId="w1"
      agents={[]}
      projects={[]}
      milestones={[]}
      columns={[]}
      artifacts={[]}
      onOpenArtifact={nothing}
      onChanged={nothing}
      onOpenTranscript={nothing}
      onSaved={nothing}
      onError={nothing}
      issues={[]}
      onOpen={nothing}
    />,
  );
}

const term = () => [...document.querySelectorAll(".props dt")].find((dt) => dt.textContent === "GitHub issue");
const titleBox = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Title" });
const editButton = () => screen.getByRole<HTMLButtonElement>("button", { name: "Edit" });

beforeEach(() => {
  api.gql.mockReset().mockResolvedValue({});
});

describe("a task's GitHub issue in the panel", () => {
  it.each(["hub", "hulahoop"] as const)("links to the issue for a task created by %s", (createdBy) => {
    show({ ...hub, createdBy });
    expect(term(), "a GitHub issue row").toBeTruthy();
    const link = term()!.nextElementSibling!.querySelector("a")!;
    expect(link.textContent).toBe("#240");
    expect(link.getAttribute("href")).toBe(hub.url);
  });

  it("says why a task is not on GitHub", () => {
    show(null, "no_milestone");
    expect(term(), "a GitHub issue row").toBeTruthy();
    expect(term()!.nextElementSibling!.textContent).toBe("Not on GitHub. Add it to a milestone to sync it.");
  });

  it("has no row for a task with no issue and nothing to say", () => {
    show(null);
    expect(term()).toBeUndefined();
  });
});

describe("the title and description of a task with a GitHub issue", () => {
  it("cannot be edited when GitHub created the task", () => {
    show(hub);
    expect(titleBox().readOnly).toBe(true);
    expect(editButton().disabled).toBe(true);
  });

  it.each([
    ["Hulahoop created", { ...hub, createdBy: "hulahoop" as const }],
    ["has no issue", null],
  ])("can be edited when the task %s", (_case, hubIssue) => {
    show(hubIssue);
    expect(titleBox().readOnly).toBe(false);
    expect(editButton().disabled).toBe(false);
  });
});

describe("what the app asks for", () => {
  const LINK = /\bhubIssue \{ number url authorLogin createdBy \}/;

  it("reads the issue with the lists and with the open task", () => {
    expect(ISSUE_SUMMARY_FIELDS).toMatch(LINK);
    expect(ISSUE_DETAIL_FIELDS).toMatch(LINK);
  });

  it("reads the hint with the open task only", () => {
    expect(ISSUE_DETAIL_FIELDS).toMatch(/\bhubIssueHint\b/);
    expect(ISSUE_SUMMARY_FIELDS).not.toMatch(/\bhubIssueHint\b/);
  });

  it("reads when the open task was created", () => {
    let own = ISSUE_DETAIL_FIELDS;
    while (/\{[^{}]*\}/.test(own)) own = own.replace(/\{[^{}]*\}/g, "");
    expect(own).toMatch(/\bcreatedAt\b/);
  });
});
