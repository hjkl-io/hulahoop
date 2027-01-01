import { render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Comment } from "../api";
import { CommentItem } from "./Activity";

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

const comment = (over: Partial<Comment>): Comment => ({
  id: "c1",
  author: "octo",
  authorType: "hub",
  body: "It still **breaks** for me.",
  pinned: false,
  createdAt: "2026-03-01T10:00:00Z",
  ...over,
});

function row(over: Partial<Comment> = {}): HTMLElement {
  const { container } = render(<ol><CommentItem comment={comment(over)} mentions={[]} /></ol>);
  return container.querySelector<HTMLElement>("#comment-c1")!;
}

describe("a comment that came from GitHub", () => {
  it("names its writer by login, beside the GitHub icon", () => {
    const li = row();
    expect(li.querySelector(".act-head strong")?.textContent).toBe("@octo");
    const mark = li.querySelector(".act-head .hub-mark");
    expect(mark, "the GitHub mark").not.toBeNull();
    expect(mark!.querySelector('svg path[d^="M9 19c-5 1.5"]')).not.toBeNull();
    expect(mark!.getAttribute("aria-label")).toBe("From GitHub");
    expect(li.querySelector("strong + .hub-mark"), "the mark follows the name").toBe(mark);
    expect(li.querySelector(".act-main")?.textContent).toContain("It still breaks for me.");
  });

  it("has a person's avatar and no agent, assistant or server chip", () => {
    const li = row();
    expect(li.querySelector(".act-head strong")?.textContent).toBe("@octo");
    expect(li.querySelector(".chip")).toBeNull();
    const avatar = li.querySelector(".av")!;
    expect(avatar.textContent).toBe("O");
    expect(avatar.classList.contains("human")).toBe(true);
  });

  it("is not mistaken for the reader when the login is `you`", () => {
    expect(row({ author: "you" }).querySelector("strong")?.textContent).toBe("@you");
  });

  it("leaves a person's own comment without the mark", () => {
    const li = row({ author: "you", authorType: "human" });
    expect(li.querySelector("strong")?.textContent).toBe("You");
    expect(li.querySelector(".hub-mark")).toBeNull();
  });
});
