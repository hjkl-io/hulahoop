import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { RepoIssueSync, RepoIssueSyncHint } from "./RepoIssueSync";

// Contract: a dropdown "Sync issues" with Off, Two-way and Inbound only,
// and under it a line only when there is something to say. A problem takes the
// line's place on Inbound and follows it on Two-way.

const NOT_CONNECTED = "GitHub is not connected. Connect it in Connectors.";
const INBOUND = "New issues become Backlog tasks. Nothing goes back to GitHub.";
const TWO_WAY =
  "Tasks in a milestone sync with issues here, and so do their milestones. Tasks without a milestone are never pushed. New issues come in as Backlog tasks.";
const MAY_NOT_WRITE = "Hulahoop's GitHub App may not write issues in `web`. Grant it Issues: Read and write.";
const STOPS = "Sync stops when you save. Tasks keep their links to their issues.";

/** The dropdown and its hint, as one repository's row places them. */
function row(mode: string, saved: string, problem: string | null = null, problemKind: string | null = null) {
  const onChange = vi.fn();
  const props = { mode, saved, problem, problemKind, onChange };
  const { container } = render(
    <>
      <RepoIssueSync {...props} />
      <RepoIssueSyncHint {...props} />
    </>,
  );
  return { onChange, hints: () => [...container.querySelectorAll("p")].map((line) => line.textContent) };
}

describe("the Sync issues dropdown", () => {
  it("offers Off, Two-way and Inbound only, in that order, and reports the choice", async () => {
    const { onChange } = row("off", "off");
    const dropdown = screen.getByRole("button", { name: "Sync issues" });
    expect(dropdown.textContent).toBe("Off");
    await userEvent.click(dropdown);
    const list = screen.getByRole("listbox", { name: "Sync issues" });
    expect(within(list).getAllByRole("option").map((option) => option.textContent)).toEqual(["Off", "Two-way", "Inbound only"]);
    await userEvent.click(within(list).getByRole("option", { name: "Two-way" }));
    expect(onChange).toHaveBeenLastCalledWith("two_way");
    await userEvent.click(dropdown);
    await userEvent.click(screen.getByRole("option", { name: "Inbound only" }));
    expect(onChange).toHaveBeenLastCalledWith("inbound");
  });

  it("shows a stored Two-way by its name", () => {
    row("two_way", "two_way");
    expect(screen.getByRole("button", { name: "Sync issues" }).textContent).toBe("Two-way");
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

  it.each(["off", "inbound", "two_way"])("says what Two-way does when the saved mode is %s", (saved) => {
    expect(row("two_way", saved).hints()).toEqual([TWO_WAY]);
    expect(screen.getByText("Tasks without a milestone are never pushed.").tagName).toBe("B");
  });

  it.each([
    ["Needs Issues write", MAY_NOT_WRITE, "issues_write"],
    ["Not connected", NOT_CONNECTED, null],
  ])("keeps the Two-way line and adds the warning %s under it", (chip, problem, kind) => {
    const { hints } = row("two_way", "two_way", problem, kind);
    expect(hints()).toEqual([TWO_WAY, `${chip} ${problem}`]);
    expect(screen.getByText(chip).className.split(" ")).toEqual(expect.arrayContaining(["chip", "warn"]));
  });

  it.each(["inbound", "two_way"])("says the sync stops when a saved %s is turned Off", (saved) => {
    expect(row("off", saved, NOT_CONNECTED).hints()).toEqual([STOPS]);
  });
});
