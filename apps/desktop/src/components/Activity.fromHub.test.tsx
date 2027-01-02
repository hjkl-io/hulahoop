import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Comment, HubIssueRef, Issue, Run } from "../api";

vi.mock("../api", () => ({ addComment: vi.fn(), gql: vi.fn(), loadRunnerCapacity: vi.fn(async () => null) }));

import Activity from "./Activity";

// jsdom has no ResizeObserver, which a comment's fold watches.
beforeEach(() => {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
});

afterEach(() => vi.unstubAllGlobals());

const hub: HubIssueRef = { number: 240, url: "https://github.com/acme/web/issues/240", authorLogin: "user", createdBy: "hub" };

const comment = {
  id: "c1",
  author: "you",
  authorType: "human",
  body: "Please look.",
  pinned: false,
  createdAt: "2026-03-01T10:00:00Z",
} as Comment;

const run = {
  id: "r1",
  agentId: "a1",
  status: "succeeded",
  adapter: "pi",
  flags: [],
  tokensIn: 0,
  tokensOut: 0,
  createdAt: "2026-03-01T12:00:00Z",
  startedAt: "2026-03-01T12:00:00Z",
  finishedAt: "2026-03-01T12:01:00Z",
} as unknown as Run;

const activity = (over: Partial<Issue>) => {
  const issue = {
    id: "i1",
    status: "in_progress",
    runs: [],
    comments: [],
    pinnedCommentId: null,
    blockedBy: null,
    createdAt: "2026-03-01T09:00:00Z",
    ...over,
  } as unknown as Issue;
  return <Activity issue={issue} agents={[]} draft="" onDraft={vi.fn()} onOpenTranscript={vi.fn()} onOpenTask={vi.fn()} onChanged={vi.fn()} onError={vi.fn()} />;
};

const show = (over: Partial<Issue>) => render(activity(over));

const rows = () => [...document.querySelectorAll<HTMLElement>(".act-list > li")];
const kinds = () => rows().map((row) => (row.classList.contains("gh") ? "hub" : row.id));

describe("where a task came from, in its activity", () => {
  it("is the oldest entry of a task GitHub created", () => {
    show({ hubIssue: hub, comments: [comment], runs: [run] });
    expect(kinds()).toEqual(["run-r1", "comment-c1", "hub"]);
    expect(rows()[2].textContent).toMatch(/From GitHub\s*· created from issue #240 by @user/);
  });

  it("stays last when the task's own time is later than a comment's", () => {
    show({ hubIssue: hub, comments: [comment], runs: [run], createdAt: "2026-03-02T00:00:00Z" });
    expect(kinds()).toEqual(["run-r1", "comment-c1", "hub"]);
  });

  it("stands in for the empty line when nothing else happened", () => {
    show({ hubIssue: hub });
    expect(kinds()).toEqual(["hub"]);
    expect(screen.queryByText(/Nothing yet/)).toBeNull();
  });

  it.each([
    ["Hulahoop created", { ...hub, createdBy: "hulahoop" as const }],
    ["has no issue", null],
  ])("is absent for a task that %s", (_case, hubIssue) => {
    show({ hubIssue, comments: [comment], runs: [run] });
    expect(kinds()).toEqual(["run-r1", "comment-c1"]);
  });

  it("shows under Comments and not under Agent runs", () => {
    show({ hubIssue: hub, comments: [comment], runs: [run] });
    fireEvent.click(screen.getByRole("button", { name: "Comments" }));
    expect(kinds()).toEqual(["comment-c1", "hub"]);
    fireEvent.click(screen.getByRole("button", { name: "Agent runs" }));
    expect(kinds()).toEqual(["run-r1"]);
  });
});

describe("the GitHub mark of a comment in the activity", () => {
  const marks = () => [...document.querySelectorAll<HTMLElement>("#comment-c1 .hub-mark")];

  it("says a comment was posted to GitHub, after its author's name", () => {
    show({ comments: [{ ...comment, postedToHub: true }] });
    expect(marks().map((mark) => mark.title)).toEqual(["Posted to GitHub"]);
    expect(marks()[0].getAttribute("aria-label")).toBe("Posted to GitHub");
    expect(document.querySelector("#comment-c1 .act-head strong + .hub-mark"), "the mark follows the name").toBe(marks()[0]);
  });

  it("says From GitHub once for a comment written there", () => {
    show({ comments: [{ ...comment, author: "octo", authorType: "hub", postedToHub: true }] });
    expect(marks().map((mark) => mark.title)).toEqual(["From GitHub"]);
  });

  it("is absent from a comment that was not posted", () => {
    show({ comments: [{ ...comment, postedToHub: false }] });
    expect(document.querySelector("#comment-c1")).not.toBeNull();
    expect(marks()).toEqual([]);
  });
});

describe("the comment box in the activity", () => {
  it("offers to post to GitHub only on a task that can", () => {
    show({ canPostToHub: true });
    expect(screen.getByRole("checkbox", { name: "Also post to GitHub" })).toBeTruthy();
    cleanup();
    show({ canPostToHub: false });
    expect(screen.queryByRole("checkbox")).toBeNull();
  });

  it("does not carry the tick over to the next task opened", () => {
    const { rerender } = show({ canPostToHub: true });
    fireEvent.click(screen.getByRole("checkbox"));
    rerender(activity({ id: "i2", canPostToHub: true }));
    expect(screen.getByRole<HTMLInputElement>("checkbox").checked).toBe(false);
  });
});
