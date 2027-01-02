import { beforeEach, describe, expect, it, vi } from "vitest";
import { gql } from "./core";

vi.mock("./core", async (original) => ({ ...(await original<typeof import("./core")>()), gql: vi.fn() }));

import { addComment, ISSUE_DETAIL_FIELDS, ISSUE_SUMMARY_FIELDS } from "./tasks";

beforeEach(() => {
  vi.mocked(gql).mockReset();
  vi.mocked(gql).mockResolvedValue({});
});

describe("adding a comment", () => {
  it("says it is not to be posted unless asked", async () => {
    await addComment("i1", "hi");
    const [document, variables] = vi.mocked(gql).mock.calls[0];
    expect(variables).toEqual({ issueId: "i1", body: "hi", postToHub: false });
    expect(document).toContain("$postToHub: Boolean");
    expect(document).toContain("postToHub: $postToHub");
  });

  it("asks the server to post it to GitHub", async () => {
    await addComment("i1", "hi", true);
    expect(vi.mocked(gql).mock.calls[0][1]).toEqual({ issueId: "i1", body: "hi", postToHub: true });
  });
});

describe("what the open task is read with", () => {
  it("includes whether it can post, which the lists do not ask for", () => {
    expect(ISSUE_DETAIL_FIELDS).toMatch(/\bcanPostToHub\b/);
    expect(ISSUE_SUMMARY_FIELDS).not.toMatch(/\bcanPostToHub\b/);
  });

  it("includes which comments were posted", () => {
    expect(ISSUE_DETAIL_FIELDS).toMatch(/comments\(newestFirst: true\) \{[^}]*\bpostedToHub\b/);
  });
});
