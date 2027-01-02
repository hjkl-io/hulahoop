import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import MilestoneOnHub from "./MilestoneOnHub";
import css from "./MilestoneOnHub.css?raw";

const widgets = { repository: "widgets", number: 3, url: "https://github.com/acme/widgets/milestone/3" };
const gadgets = { repository: "gadgets", number: 7, url: "https://github.com/acme/gadgets/milestone/7" };

describe("MilestoneOnHub", () => {
  it("names each repository in the order given, as a link to its milestone in a new window", () => {
    const { container } = render(<MilestoneOnHub hubMilestones={[widgets, gadgets]} />);
    expect(container.textContent).toBe("Synced to GitHub as a milestone on widgets, gadgets");
    const links = screen.getAllByRole("link");
    expect(links.map((link) => [link.textContent, link.getAttribute("href")])).toEqual([
      ["widgets", widgets.url],
      ["gadgets", gadgets.url],
    ]);
    for (const link of links) {
      expect(link.getAttribute("target")).toBe("_blank");
      expect(link.getAttribute("rel")).toContain("noreferrer");
    }
  });

  it("has no comma for one repository", () => {
    const { container } = render(<MilestoneOnHub hubMilestones={[widgets]} />);
    expect(container.textContent).toBe("Synced to GitHub as a milestone on widgets");
  });

  it.each([[[]], [undefined]])("renders nothing for %j", (none) => {
    const { container } = render(<MilestoneOnHub hubMilestones={none} />);
    expect(container.innerHTML).toBe("");
  });

  it("is styled with the tokens", () => {
    expect(css).toMatch(/\.ms-hub\s*\{[^}]*var\(--/);
    expect(css).not.toMatch(/#[0-9a-f]{3,8}\b|\d(px|rem|em)\b/i);
  });
});
