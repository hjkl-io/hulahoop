import type { HubIssueRef, Issue } from "../api";
import { createdOnHub } from "../hubIssue";
import Icon from "../Icon";
import { fmtWhen } from "./TaskBits";
import "./FromHubRow.css";

/** The entry for the row, as a list: one for a task GitHub created, none otherwise or under the runs filter. */
export function fromHubEntries(issue: Pick<Issue, "hubIssue" | "createdAt">, runsOnly: boolean): { at: string; hub: HubIssueRef }[] {
  if (runsOnly || !issue.hubIssue || !createdOnHub(issue)) return [];
  return [{ at: issue.createdAt ?? "", hub: issue.hubIssue }];
}

/** The start of a task's activity when it came from GitHub: which issue, and who opened it. */
export default function FromHubRow({ hub, at }: { hub: HubIssueRef; at: string }) {
  return (
    <li className="act gh">
      <span className="gh-ic" aria-hidden="true">
        <Icon name="github" size={14} />
      </span>
      <div className="act-b">
        <strong>From GitHub</strong>
        <span>
          · created from issue{" "}
          <a href={hub.url} target="_blank" rel="noreferrer">
            #{hub.number}
          </a>{" "}
          by @{hub.authorLogin}
        </span>
        <time className="dim">{fmtWhen(at)}</time>
      </div>
    </li>
  );
}
