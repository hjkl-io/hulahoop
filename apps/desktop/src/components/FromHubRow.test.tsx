import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import FromHubRow, { fromHubEntries } from "./FromHubRow";
import css from "./FromHubRow.css?raw";

const hub = { number: 240, url: "https://github.com/acme/web/issues/240", authorLogin: "user", createdBy: "hub" as const };
const createdAt = "2026-03-01T10:00:00Z";

describe("FromHubRow", () => {
  it("says which issue the task came from and who wrote it", () => {
    const { container } = render(<ol><FromHubRow hub={hub} at={createdAt} /></ol>);
    const row = container.querySelector("li.act.gh")!;
    expect(row.textContent).toMatch(/^From GitHub\s*· created from issue #240 by @user/);
    expect(row.querySelector('svg path[d^="M9 19c-5 1.5"]'), "the GitHub icon").not.toBeNull();
    expect(row.querySelector("time")?.textContent).not.toBe("");
    const link = screen.getByRole("link", { name: "#240" });
    expect(link.getAttribute("href")).toBe(hub.url);
    expect(link.getAttribute("target")).toBe("_blank");
  });

  it("is neutral: no avatar, no chip, not Lumi's colour", () => {
    const { container } = render(<ol><FromHubRow hub={hub} at={createdAt} /></ol>);
    expect(container.querySelector(".av, .chip, .lumi")).toBeNull();
    expect(css).toMatch(/\.act\.gh\s*\{[^}]*background:\s*var\(--bg-2\)/);
    expect(css).not.toContain("--accent-soft");
  });
});

describe("fromHubEntries", () => {
  it("answers one entry, timed at the task's creation, for a task GitHub created", () => {
    expect(fromHubEntries({ hubIssue: hub, createdAt }, false)).toEqual([{ at: createdAt, hub }]);
  });

  it("answers none for a task Hulahoop created, one with no link, or under the runs filter", () => {
    expect(fromHubEntries({ hubIssue: { ...hub, createdBy: "hulahoop" }, createdAt }, false)).toEqual([]);
    expect(fromHubEntries({ hubIssue: null, createdAt }, false)).toEqual([]);
    expect(fromHubEntries({ createdAt }, false)).toEqual([]);
    expect(fromHubEntries({ hubIssue: hub, createdAt }, true)).toEqual([]);
  });
});
