import { render, screen, within } from "@testing-library/react";
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { Project, Repo, Workspace } from "../api";

const api = vi.hoisted(() => ({ gql: vi.fn() }));

vi.mock("../api", async (importOriginal) => ({ ...(await importOriginal<typeof import("../api")>()), ...api }));

import { Projects } from "./Misc";

// jsdom has <dialog> but not its modal methods.
beforeAll(() => {
  HTMLDialogElement.prototype.showModal = function showModal(this: HTMLDialogElement) {
    this.setAttribute("open", "");
  };
  HTMLDialogElement.prototype.close = function close(this: HTMLDialogElement) {
    this.removeAttribute("open");
  };
});

beforeEach(() => {
  api.gql.mockResolvedValue({});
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

function projects(extra: Record<string, unknown>, shown: Project[] = []) {
  return (
    <Projects
      {...extra}
      projects={shown}
      issues={[]}
      milestones={[]}
      workspace={workspace}
      onChanged={async () => {}}
      onOpenTasks={() => {}}
    />
  );
}

describe("Projects page, asked to create from the menu", () => {
  it("opens New project once and reports the request handled", () => {
    const onCreateHandled = vi.fn();
    const view = render(projects({ createRequested: true, onCreateHandled }));
    expect(screen.getByRole("dialog", { name: "New project" })).toBeTruthy();
    expect(onCreateHandled).toHaveBeenCalledTimes(1);
    view.rerender(projects({ createRequested: false, onCreateHandled }));
    expect(screen.getByRole("dialog", { name: "New project" })).toBeTruthy();
    expect(onCreateHandled).toHaveBeenCalledTimes(1);
  });

  it("opens nothing without a request", () => {
    const onCreateHandled = vi.fn();
    render(projects({ createRequested: false, onCreateHandled }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(onCreateHandled).not.toHaveBeenCalled();
  });
});

describe("Projects page, a repository whose issues sync", () => {
  const repo = (id: string, name: string, issueSync?: string) =>
    ({ id, name, remoteUrl: `https://github.com/acme/${name}.git`, vcs: "jj", baseBookmark: "main", issueSync }) as unknown as Repo;
  const shop = (repos: Repo[]): Project => ({ id: "p1", name: "Shop", prefix: "SHP", color: "#2f7ad8", repos });
  const chip = (name: string) => screen.getByText(name).closest(".repo-chip") as HTMLElement;

  it("shows the sync icon on that repository's chip and on no other", () => {
    render(projects({}, [shop([repo("r1", "api", "inbound"), repo("r2", "web", "off")])]));
    expect(within(chip("api")).getByTitle("Issues sync with GitHub").querySelector("svg")).toBeTruthy();
    expect(within(chip("web")).queryByTitle("Issues sync with GitHub")).toBeNull();
  });

  it("shows none when the server gave no mode", () => {
    render(projects({}, [shop([repo("r1", "api")])]));
    expect(chip("api")).toBeTruthy();
    expect(screen.queryByTitle("Issues sync with GitHub")).toBeNull();
  });
});
