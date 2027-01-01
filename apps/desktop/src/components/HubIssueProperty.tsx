import type { HubIssueRef } from "../api";
import Icon from "../Icon";

/** The "GitHub issue" row of a task's properties; nothing for a task with no issue. */
export default function HubIssueProperty({ hubIssue }: { hubIssue?: HubIssueRef | null }) {
  if (!hubIssue) return null;
  return (
    <>
      <dt>GitHub issue</dt>
      <dd className="props-text">
        <a className="chip info" href={hubIssue.url} target="_blank" rel="noreferrer">
          <Icon name="issue" size={12} />#{hubIssue.number}
        </a>
      </dd>
    </>
  );
}
