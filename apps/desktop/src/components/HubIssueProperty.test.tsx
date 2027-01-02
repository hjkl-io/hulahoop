import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import HubIssueProperty from "./HubIssueProperty";

const hubIssue = { number: 240, url: "https://github.com/acme/web/issues/240", authorLogin: "user", createdBy: "hub" as const };

describe("HubIssueProperty", () => {
  it("links the number to the issue, in a new window", () => {
    render(<dl><HubIssueProperty hubIssue={hubIssue} /></dl>);
    const term = screen.getByText("GitHub issue");
    expect(term.tagName).toBe("DT");
    const link = screen.getByRole("link", { name: "#240" });
    expect(term.nextElementSibling?.contains(link)).toBe(true);
    expect(link.getAttribute("href")).toBe(hubIssue.url);
    expect(link.getAttribute("target")).toBe("_blank");
    expect(link.getAttribute("rel")).toContain("noreferrer");
  });

  it.each([null, undefined])("renders nothing for %s", (none) => {
    const { container } = render(<HubIssueProperty hubIssue={none} />);
    expect(container.innerHTML).toBe("");
  });

  it.each([
    ["no_milestone", "Not on GitHub. Add it to a milestone to sync it."],
    ["next_sync", "Becomes an issue on the next sync."],
    ["inbound_only", "Not on GitHub. This project only takes issues in."],
    ["no_repository", "Not on GitHub. It needs a repository first."],
  ])("says why a task is not on GitHub for %s", (hint, note) => {
    render(<dl><HubIssueProperty hubIssue={null} hint={hint} /></dl>);
    const term = screen.getByText("GitHub issue");
    expect(term.tagName).toBe("DT");
    const value = term.nextElementSibling!;
    expect(value.textContent).toBe(note);
    expect(value.matches(".muted") || value.querySelector(".muted") !== null, "the note is muted").toBe(true);
    expect(screen.queryByRole("link")).toBeNull();
  });

  it("shows the issue, not a hint, when there are both", () => {
    const { container } = render(<dl><HubIssueProperty hubIssue={hubIssue} hint="next_sync" /></dl>);
    expect(screen.getByRole("link", { name: "#240" })).toBeTruthy();
    expect(container.querySelectorAll("dd")).toHaveLength(1);
    expect(container.textContent).not.toContain("next sync");
  });

  it.each([null, "a_word_from_a_newer_server"])("renders nothing for the hint %s", (hint) => {
    const { container } = render(<HubIssueProperty hubIssue={null} hint={hint} />);
    expect(container.innerHTML).toBe("");
  });
});
