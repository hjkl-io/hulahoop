import type { HubIssueRef } from "./api";

/** Whether GitHub created the task, and so owns its title and description. */
export function createdOnHub(issue: { hubIssue?: HubIssueRef | null }): boolean {
  return issue.hubIssue?.createdBy === "hub";
}
