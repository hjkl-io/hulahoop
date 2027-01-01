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
});
