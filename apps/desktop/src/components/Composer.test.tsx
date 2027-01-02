import { act, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { addComment, gql, type Issue } from "../api";

vi.mock("../api", () => ({ addComment: vi.fn(), gql: vi.fn() }));

import Composer from "./Composer";

const DRAFT = "Fixed in the next release.";
const LABEL = "Also post to GitHub";

const task = (over: Partial<Issue> = {}) =>
  ({ id: "i1", status: "in_progress", runs: [], comments: [], pinnedCommentId: null, blockedBy: null, canPostToHub: true, ...over }) as unknown as Issue;

const resumable = () => task({ status: "blocked", resumeOffered: true });

const onError = vi.fn();
const onChanged = vi.fn();
let draft = "";

/** Keeps the draft as the task screen does. */
function Box({ issue }: { issue: Issue }) {
  const [text, setText] = useState(DRAFT);
  draft = text;
  return <Composer issue={issue} candidates={[]} asked={false} draft={text} onDraft={setText} onChanged={onChanged} onError={onError} />;
}

const tick = () => screen.getByRole<HTMLInputElement>("checkbox", { name: LABEL });
const button = (name: string) => screen.getByRole<HTMLButtonElement>("button", { name });
const sent = () => vi.mocked(addComment).mock.calls;

/** Clicks Comment and waits until the send is over, whichever way it went. */
async function comment() {
  await act(async () => {
    fireEvent.click(button("Comment"));
  });
}

beforeEach(() => {
  onError.mockReset();
  onChanged.mockReset();
  vi.mocked(gql).mockReset();
  vi.mocked(addComment).mockReset();
  vi.mocked(addComment).mockResolvedValue(undefined);
});

describe("the offer to post a comment to GitHub", () => {
  it("is there, and off, on a task that can post", () => {
    render(<Box issue={task()} />);
    expect(tick().checked).toBe(false);
  });

  it.each([false, undefined])("is absent when canPostToHub is %s", (canPostToHub) => {
    render(<Box issue={task({ canPostToHub })} />);
    expect(button("Comment")).toBeTruthy();
    expect(screen.queryByRole("checkbox")).toBeNull();
  });
});

describe("sending a comment", () => {
  it("posts it when ticked, then clears the text and the tick", async () => {
    render(<Box issue={task()} />);
    fireEvent.click(tick());
    expect(tick().checked).toBe(true);

    await comment();

    expect(sent()).toEqual([["i1", DRAFT, true]]);
    expect(onChanged).toHaveBeenCalled();
    expect(draft).toBe("");
    expect(tick().checked).toBe(false);
  });

  it("posts it with ⌘↵ too", async () => {
    render(<Box issue={task()} />);
    fireEvent.click(tick());

    await act(async () => {
      fireEvent.keyDown(screen.getByRole("textbox", { name: "Comment" }), { key: "Enter", metaKey: true });
    });

    expect(sent()).toEqual([["i1", DRAFT, true]]);
    expect(tick().checked).toBe(false);
  });

  it("does not post it when unticked", async () => {
    render(<Box issue={task()} />);
    await comment();
    expect(sent()).toEqual([["i1", DRAFT]]);
  });

  it("keeps the text and the tick when it is refused", async () => {
    vi.mocked(addComment).mockRejectedValue(new Error("GitHub refused the comment"));
    render(<Box issue={task()} />);
    fireEvent.click(tick());

    await comment();

    expect(onError).toHaveBeenCalledWith("GitHub refused the comment");
    expect(draft).toBe(DRAFT);
    expect(tick().checked).toBe(true);
  });

  it("does not post it once the task stopped offering it", async () => {
    const { rerender } = render(<Box issue={task()} />);
    fireEvent.click(tick());
    rerender(<Box issue={task({ canPostToHub: false })} />);

    await comment();

    expect(sent()).toEqual([["i1", DRAFT]]);
  });
});

describe("Comment and resume beside the tick", () => {
  it("is disabled, and says why, only while ticked", () => {
    render(<Box issue={resumable()} />);
    const resume = () => button("Comment and resume");
    expect(resume().disabled).toBe(false);

    fireEvent.click(tick());
    expect(resume().disabled).toBe(true);
    expect(resume().title).toBe("A comment posted to GitHub is sent with Comment");
    expect(button("Comment").disabled).toBe(false);

    fireEvent.click(tick());
    expect(resume().disabled).toBe(false);
    expect(resume().hasAttribute("title")).toBe(false);
  });

  it("is enabled again once the task stopped offering to post", () => {
    const { rerender } = render(<Box issue={resumable()} />);
    fireEvent.click(tick());
    rerender(<Box issue={task({ status: "blocked", resumeOffered: true, canPostToHub: false })} />);
    expect(button("Comment and resume").disabled).toBe(false);
  });
});
