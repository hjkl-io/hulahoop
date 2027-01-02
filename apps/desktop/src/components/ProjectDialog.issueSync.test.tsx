import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { IssueSummary, Project, Repo, Workspace } from "../api";

// Contract: every linked repository's row has the "Sync issues" dropdown
// without being opened, and Save sends setRepoIssueSync only for the rows that
// changed, last, once each row has an id.

const api = vi.hoisted(() => ({
  gql: vi.fn(),
  addRepo: vi.fn(),
  createProject: vi.fn(),
  unlinkRepo: vi.fn(),
  setBaseBookmark: vi.fn(),
  setRepoIssueSync: vi.fn(),
  updateProject: vi.fn(),
  setProjectPrefix: vi.fn(),
  loadGithubRepos: vi.fn(),
  fetchRepo: vi.fn(),
}));

vi.mock("../api", async (importOriginal) => ({ ...(await importOriginal<typeof import("../api")>()), ...api }));

import ProjectDialog from "./ProjectDialog";

// jsdom has <dialog> but not its modal methods.
beforeAll(() => {
  HTMLDialogElement.prototype.showModal = function showModal(this: HTMLDialogElement) {
    this.setAttribute("open", "");
  };
  HTMLDialogElement.prototype.close = function close(this: HTMLDialogElement) {
    this.removeAttribute("open");
  };
});

const workspace: Workspace = {
  id: "w1",
  name: "Acme",
  slug: "acme",
  defaultPrefix: "HUL",
  lumiHarness: null,
  lumiModel: null,
  timeZone: null,
};

const NOT_CONNECTED = "GitHub is not connected. Connect it in Connectors.";
const INBOUND = "New issues become Backlog tasks. Nothing goes back to GitHub.";
const STOPS = "Sync stops when you save. Tasks keep their links to their issues.";

const MAY_NOT_WRITE = "Hulahoop's GitHub App may not write issues in `api`. Grant it Issues: Read and write.";

const repo = (
  id: string,
  name: string,
  issueSync: string,
  issueSyncProblem: string | null = null,
  issueSyncProblemKind: string | null = null,
) =>
  ({
    id,
    name,
    remoteUrl: `https://github.com/acme/${name}.git`,
    vcs: "jj",
    baseBookmark: "main",
    contractVersion: "1",
    fetchedAt: null,
    description: null,
    unlinkRefusal: null,
    issueSync,
    issueSyncProblem,
    issueSyncProblemKind,
  }) as Repo;

const project = (...repos: Repo[]): Project => ({ id: "p1", name: "Billing", prefix: "BIL", color: "#2f7ad8", repos });

function setup(shown: Project | null) {
  const onClose = vi.fn();
  render(
    <ProjectDialog
      workspace={workspace}
      project={shown}
      projects={shown ? [shown] : []}
      issues={[] as IssueSummary[]}
      reload={vi.fn().mockResolvedValue(undefined)}
      notify={vi.fn()}
      onClose={onClose}
    />,
  );
  return onClose;
}

/** The dialog as the Projects screen shows it: a reload gives it what the server has by then. */
function setupReloading(shown: Project | null, before: Project[], after: Project[], shownAfter: Project | null) {
  const onClose = vi.fn();
  function Screen() {
    const [reloaded, setReloaded] = useState(false);
    return (
      <ProjectDialog
        workspace={workspace}
        project={reloaded ? shownAfter : shown}
        projects={reloaded ? after : before}
        issues={[]}
        reload={async () => setReloaded(true)}
        notify={vi.fn()}
        onClose={onClose}
      />
    );
  }
  render(<Screen />);
  return { onClose };
}

/** The row of the linked repository called `name`. */
const row = (name: string) => screen.getByRole("button", { name }).closest("li") as HTMLElement;
const dropdown = (name: string) => within(row(name)).getByRole("button", { name: "Sync issues" });

async function choose(name: string, mode: "Off" | "Two-way" | "Inbound only") {
  await userEvent.click(dropdown(name));
  await userEvent.click(screen.getByRole("option", { name: mode }));
}

async function linkLocal(path: string) {
  await userEvent.click(screen.getByRole("button", { name: /Link a repository/ }));
  fireEvent.change(await screen.findByLabelText("Add a local repository"), { target: { value: path } });
  await userEvent.click(screen.getByRole("button", { name: "Add" }));
}

async function save(onClose: ReturnType<typeof vi.fn>, button = "Save changes") {
  await userEvent.click(screen.getByRole("button", { name: button }));
  await waitFor(() => expect(onClose).toHaveBeenCalled());
}

const order = (mock: ReturnType<typeof vi.fn>) => mock.mock.invocationCallOrder[0];

beforeEach(() => {
  for (const mock of Object.values(api)) mock.mockReset().mockResolvedValue(undefined);
  api.gql.mockResolvedValue({ updateRepo: { id: "r1" } });
  api.addRepo.mockResolvedValue("r-new");
  api.loadGithubRepos.mockResolvedValue([]);
});

describe("ProjectDialog, Sync issues on each row", () => {
  it("shows the stored mode on every closed row, and no line for Off", () => {
    setup(project(repo("r1", "api", "inbound"), repo("r2", "web", "off", NOT_CONNECTED)));
    expect(dropdown("api").textContent).toBe("Inbound only");
    expect(dropdown("web").textContent).toBe("Off");
    expect(within(row("api")).getByText(INBOUND)).toBeTruthy();
    expect(within(row("web")).queryByText(INBOUND)).toBeNull();
    expect(screen.queryByText(NOT_CONNECTED, { exact: false })).toBeNull();
  });

  it("takes a repository the server gave no mode as Off", () => {
    setup(project({ ...repo("r1", "api", "off"), issueSync: undefined } as Repo));
    expect(dropdown("api").textContent).toBe("Off");
  });

  it("shows the server's problem on an Inbound row", () => {
    setup(project(repo("r1", "api", "inbound", NOT_CONNECTED)));
    expect(row("api").textContent).toContain(NOT_CONNECTED);
  });

  it("says a Two-way row needs Issues write, in the server's words", () => {
    setup(project(repo("r1", "api", "two_way", MAY_NOT_WRITE, "issues_write")));
    expect(dropdown("api").textContent).toBe("Two-way");
    expect(within(row("api")).getByText("Needs Issues write")).toBeTruthy();
    expect(row("api").textContent).toContain(MAY_NOT_WRITE);
  });

  it.each(["inbound", "two_way"])("says the sync stops when a saved %s row is turned Off", async (saved) => {
    setup(project(repo("r1", "api", saved)));
    await choose("api", "Off");
    expect(within(row("api")).getByText(STOPS)).toBeTruthy();
  });

  it("has no dropdown on a row that will be unlinked", async () => {
    setup(project(repo("r1", "api", "inbound"), repo("r2", "web", "off")));
    await userEvent.click(screen.getByRole("button", { name: "Unlink api" }));
    expect(screen.getAllByRole("button", { name: "Sync issues" })).toHaveLength(1);
    expect(screen.queryByText(INBOUND)).toBeNull();
  });
});

describe("ProjectDialog, saving Sync issues", () => {
  it("sends nothing when no mode changed", async () => {
    const onClose = setup(project(repo("r1", "api", "inbound"), repo("r2", "web", "off")));
    expect(screen.getAllByRole("button", { name: "Sync issues" })).toHaveLength(2);
    await save(onClose);
    expect(api.setRepoIssueSync).not.toHaveBeenCalled();
  });

  it("sends only the row that changed", async () => {
    const onClose = setup(project(repo("r1", "api", "off"), repo("r2", "web", "off")));
    await choose("web", "Inbound only");
    await save(onClose);
    expect(api.setRepoIssueSync.mock.calls).toEqual([["r2", "inbound"]]);
  });

  it("sends Two-way by the server's word for it", async () => {
    const onClose = setup(project(repo("r1", "api", "inbound")));
    await choose("api", "Two-way");
    await save(onClose);
    expect(api.setRepoIssueSync.mock.calls).toEqual([["r1", "two_way"]]);
  });

  it("sends nothing for a changed row that is unlinked", async () => {
    const onClose = setup(project(repo("r1", "api", "off")));
    await choose("api", "Inbound only");
    await userEvent.click(screen.getByRole("button", { name: "Unlink api" }));
    await save(onClose);
    expect(api.unlinkRepo).toHaveBeenCalledWith("r1");
    expect(api.setRepoIssueSync).not.toHaveBeenCalled();
  });

  it("sends a newly linked repository's mode with the id it was given", async () => {
    const onClose = setup(project(repo("r1", "api", "off")));
    await linkLocal("/srv/tools");
    await choose("tools", "Inbound only");
    await save(onClose);
    expect(api.addRepo).toHaveBeenCalledTimes(1);
    expect(api.setRepoIssueSync.mock.calls).toEqual([["r-new", "inbound"]]);
  });

  it("shows the server's refusal and has already saved the other edits", async () => {
    const refusal = "`api` has no remote on a code hub, so it has no issues to sync.";
    api.setRepoIssueSync.mockRejectedValue(new Error(refusal));
    const onClose = setup(project(repo("r1", "api", "off"), repo("r2", "web", "off")));
    await choose("api", "Inbound only");
    await userEvent.click(screen.getByRole("button", { name: "web" }));
    fireEvent.change(screen.getByLabelText("Base bookmark"), { target: { value: "trunk" } });
    await userEvent.click(screen.getByRole("button", { name: "Save changes" }));
    expect((await screen.findByRole("alert")).textContent).toBe(refusal);
    expect(api.setBaseBookmark).toHaveBeenCalledWith("r2", "trunk");
    expect(onClose).not.toHaveBeenCalled();
  });

  it("sets a new project's modes after it is created, by the ids it answers", async () => {
    api.createProject.mockResolvedValue({
      id: "p9",
      repos: [
        { id: "n-web", name: "web" },
        { id: "n-api", name: "api" },
      ],
    });
    const onClose = setup(null);
    fireEvent.change(screen.getByLabelText("Name"), { target: { value: "Shop" } });
    await linkLocal("/srv/api");
    await linkLocal("/srv/web");
    await choose("web", "Inbound only");
    await save(onClose, "Create project");
    expect(api.createProject).toHaveBeenCalledTimes(1);
    expect(api.setRepoIssueSync.mock.calls).toEqual([["n-web", "inbound"]]);
    expect(order(api.createProject)).toBeLessThan(order(api.setRepoIssueSync));
  });

  it("does not add a repository again when its mode was refused and Save is pressed again", async () => {
    api.setRepoIssueSync.mockRejectedValueOnce(new Error("refused"));
    const before = project(repo("r1", "api", "off"));
    const after = project(repo("r1", "api", "off"), { ...repo("r-new", "tools", "off"), remoteUrl: "/srv/tools" });
    const { onClose } = setupReloading(before, [before], [after], after);
    await linkLocal("/srv/tools");
    await choose("tools", "Inbound only");
    await userEvent.click(screen.getByRole("button", { name: "Save changes" }));
    await screen.findByRole("alert");
    await choose("tools", "Off");
    await save(onClose);
    expect(api.addRepo).toHaveBeenCalledTimes(1);
    expect(api.setRepoIssueSync.mock.calls).toEqual([["r-new", "inbound"]]);
  });

  it("does not create a project again when a mode was refused and Save is pressed again", async () => {
    api.createProject.mockResolvedValue({ id: "p1", repos: [{ id: "n-api", name: "api" }] });
    api.setRepoIssueSync.mockRejectedValueOnce(new Error("refused"));
    const made = { ...project({ ...repo("n-api", "api", "off"), remoteUrl: "/srv/api" }), name: "Shop", prefix: "SHO" };
    const { onClose } = setupReloading(null, [], [made], null);
    fireEvent.change(screen.getByLabelText("Name"), { target: { value: "Shop" } });
    await linkLocal("/srv/api");
    await choose("api", "Inbound only");
    await userEvent.click(screen.getByRole("button", { name: "Create project" }));
    expect((await screen.findByRole("alert")).textContent).toBe("refused");
    await save(onClose);
    expect(api.createProject).toHaveBeenCalledTimes(1);
    expect(api.addRepo).not.toHaveBeenCalled();
    expect(api.setRepoIssueSync.mock.calls).toEqual([
      ["n-api", "inbound"],
      ["n-api", "inbound"],
    ]);
  });
});
