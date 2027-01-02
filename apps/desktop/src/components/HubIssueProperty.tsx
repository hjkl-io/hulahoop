import type { HubIssueRef } from "../api";
import Icon from "../Icon";

/** Why a task is not on GitHub, by the server's word for it. */
const NOTES = new Map([
  ["no_milestone", "Not on GitHub. Add it to a milestone to sync it."],
  ["next_sync", "Becomes an issue on the next sync."],
  ["inbound_only", "Not on GitHub. This project only takes issues in."],
  ["no_repository", "Not on GitHub. It needs a repository first."],
]);

interface HubIssuePropertyProps {
  hubIssue?: HubIssueRef | null;
  /** The server's word for why there is no issue. */
  hint?: string | null;
}

/** The "GitHub issue" row of a task's properties: the issue, or why there is none; nothing without either. */
export default function HubIssueProperty({ hubIssue, hint }: HubIssuePropertyProps) {
  if (hubIssue) {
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
  const note = hint && NOTES.get(hint);
  if (!note) return null;
  return (
    <>
      <dt>GitHub issue</dt>
      <dd className="props-text muted">{note}</dd>
    </>
  );
}
