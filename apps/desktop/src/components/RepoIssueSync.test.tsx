import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { RepoIssueSync, RepoIssueSyncHint } from "./RepoIssueSync";

// Contract: a dropdown "Sync issues" with Off and Inbound only, and under it
// at most one line, shown only when it says something.

const NOT_CONNECTED = "GitHub is not connected. Connect it in Connectors.";
const INBOUND = "New issues become Backlog tasks. Nothing goes back to GitHub.";
const STOPS = "Sync stops when you save. Tasks keep their links to their issues.";

/** The dropdown and its hint, as one repository's row places them. */
function row(mode: string, saved: string, problem: string | null = null) {
  const onChange = vi.fn();
  const props = { mode, saved, problem, onChange };
  const { container } = render(
    <>
      <RepoIssueSync {...props} />
      <RepoIssueSyncHint {...props} />
    </>,
  );
  return { onChange, hints: () => [...container.querySelectorAll("p")].map((line) => line.textContent) };
}

describe("the Sync issues dropdown", () => {
  it("offers Off and Inbound only, and reports the choice", async () => {
    const { onChange } = row("off", "off");
    const dropdown = screen.getByRole("button", { name: "Sync issues" });
    expect(dropdown.textContent).toBe("Off");
    await userEvent.click(dropdown);
    const list = screen.getByRole("listbox", { name: "Sync issues" });
    expect(within(list).getAllByRole("option").map((option) => option.textContent)).toEqual(["Off", "Inbound only"]);
    await userEvent.click(within(list).getByRole("option", { name: "Inbound only" }));
    expect(onChange).toHaveBeenCalledWith("inbound");
  });
});

describe("the line under it", () => {
  it("is absent for an unchanged Off, even when GitHub is not connected", () => {
    expect(row("off", "off", NOT_CONNECTED).hints()).toEqual([]);
  });

  it.each(["off", "inbound"])("says what Inbound does when the saved mode is %s", (saved) => {
    expect(row("inbound", saved).hints()).toEqual([INBOUND]);
  });

  it("warns with the problem instead when Inbound cannot work", () => {
    const { hints } = row("inbound", "inbound", NOT_CONNECTED);
    expect(hints()).toHaveLength(1);
    expect(hints()[0]).toContain(NOT_CONNECTED);
    expect(screen.getByText("Not connected").className.split(" ")).toEqual(expect.arrayContaining(["chip", "warn"]));
    expect(screen.queryByText(INBOUND)).toBeNull();
  });

  it("says the sync stops when a saved Inbound is turned Off", () => {
    expect(row("off", "inbound", NOT_CONNECTED).hints()).toEqual([STOPS]);
  });
});
