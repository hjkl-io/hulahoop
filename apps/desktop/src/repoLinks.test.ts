import { describe, expect, it } from "vitest";
import { isLinked, linkedCount, linkOrRestore, restoreAt, syncChanges, unlinkAt, withCreatedIds, type DraftRepo } from "./repoLinks";

const saved: DraftRepo = {
  id: "r1",
  name: "api",
  remoteUrl: "https://github.com/acme/api.git",
  baseBookmark: "trunk",
  description: "The billing API.",
  issueSync: "off",
};
const fresh: DraftRepo = {
  name: "web",
  remoteUrl: "https://github.com/acme/web.git",
  baseBookmark: "main",
  description: "",
  issueSync: "off",
};

describe("unlinkAt", () => {
  it("marks a saved repository removed and keeps it in place", () => {
    const after = unlinkAt([saved, fresh], 0);
    expect(after).toHaveLength(2);
    expect(after[0]).toEqual({ ...saved, removed: true });
    expect(after[1]).toBe(fresh);
  });

  it("drops a repository linked in this dialog", () => {
    expect(unlinkAt([saved, fresh], 1)).toEqual([saved]);
  });

  it("leaves the list it was given alone", () => {
    const repos = [saved];
    unlinkAt(repos, 0);
    expect(repos[0].removed).toBeUndefined();
  });
});

describe("restoreAt", () => {
  it("clears removed and keeps the same id and fields", () => {
    const after = restoreAt(unlinkAt([saved], 0), 0);
    expect(after[0].id).toBe("r1");
    expect(after[0].removed).toBeFalsy();
    expect(after[0]).toMatchObject(saved);
  });
});

describe("linkOrRestore", () => {
  it("puts back the same removed repository when its url is picked again", () => {
    const picked: DraftRepo = { name: "api", remoteUrl: saved.remoteUrl, baseBookmark: "main", description: "", issueSync: "off" };
    const after = linkOrRestore(unlinkAt([saved, fresh], 0), picked);
    expect(after).toHaveLength(2);
    expect(after[0].id).toBe("r1");
    expect(after[0].removed).toBeFalsy();
    expect(after[0].baseBookmark).toBe("trunk");
    expect(after[0].description).toBe("The billing API.");
  });

  it("appends a repository that is not in the list", () => {
    expect(linkOrRestore([saved], fresh)).toEqual([saved, fresh]);
  });
});

describe("isLinked", () => {
  it("is true for a linked repository", () => {
    expect(isLinked([saved], saved.remoteUrl)).toBe(true);
  });

  it("is false for a removed one and for one not in the list", () => {
    expect(isLinked(unlinkAt([saved], 0), saved.remoteUrl)).toBe(false);
    expect(isLinked([saved], fresh.remoteUrl)).toBe(false);
  });
});

describe("linkedCount", () => {
  it("counts only what is not removed", () => {
    expect(linkedCount([saved, fresh])).toBe(2);
    expect(linkedCount(unlinkAt([saved, fresh], 0))).toBe(1);
    expect(linkedCount([])).toBe(0);
  });
});

describe("syncChanges", () => {
  const inbound = { ...saved, issueSync: "inbound" };

  it("gives only the saved repositories whose mode differs from the stored one", () => {
    const other = { ...saved, id: "r2", name: "web" };
    expect(syncChanges([inbound, other], [{ id: "r1", issueSync: "off" }, { id: "r2", issueSync: "off" }])).toEqual([
      { id: "r1", mode: "inbound" },
    ]);
    expect(syncChanges([saved], [{ id: "r1", issueSync: "inbound" }])).toEqual([{ id: "r1", mode: "off" }]);
  });

  it("takes a repository stored without a mode as off", () => {
    expect(syncChanges([saved], [{ id: "r1" }])).toEqual([]);
    expect(syncChanges([inbound], [{ id: "r1" }])).toEqual([{ id: "r1", mode: "inbound" }]);
  });

  it("leaves out a removed repository and one with no id", () => {
    expect(syncChanges(unlinkAt([inbound], 0), [{ id: "r1", issueSync: "off" }])).toEqual([]);
    expect(syncChanges([{ ...fresh, issueSync: "inbound" }], [])).toEqual([]);
  });
});

describe("withCreatedIds", () => {
  const draft = (name: string, issueSync: string): DraftRepo => ({ ...fresh, name, remoteUrl: `/srv/${issueSync}/${name}`, issueSync });

  it("gives each draft the id of the created repository of its name, in any order", () => {
    const after = withCreatedIds([draft("api", "off"), draft("web", "inbound")], [
      { id: "n2", name: "web" },
      { id: "n1", name: "api" },
    ]);
    expect(after.map(({ id, name, issueSync }) => [id, name, issueSync])).toEqual([
      ["n1", "api", "off"],
      ["n2", "web", "inbound"],
    ]);
  });

  it("never gives one created repository to two drafts of the same name", () => {
    const after = withCreatedIds([draft("api", "off"), draft("api", "inbound")], [
      { id: "n1", name: "api" },
      { id: "n2", name: "api" },
    ]);
    expect(after.map((repo) => repo.id)).toEqual(["n1", "n2"]);
  });
});
