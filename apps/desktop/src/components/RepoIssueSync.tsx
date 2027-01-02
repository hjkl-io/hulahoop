import Select from "./Select";
import "./RepoIssueSync.css";

const MODES = [
  { value: "off", label: "Off" },
  { value: "two_way", label: "Two-way" },
  { value: "inbound", label: "Inbound only" },
];

interface IssueSyncProps {
  /** The mode chosen in the dialog. */
  mode: string;
  /** The mode the server has; `off` for a repository it does not have yet. */
  saved: string;
  /** Why the repository's issues could not be synced, in the server's words. */
  problem?: string | null;
  /** `issues_write` when the problem is the missing Issues write permission. */
  problemKind?: string | null;
}

/** The "Sync issues" dropdown on a repository's row in the project dialog. */
export function RepoIssueSync({ mode, onChange }: IssueSyncProps & { onChange: (mode: string) => void }) {
  return <Select label="Sync issues" value={mode} options={MODES} onChange={onChange} />;
}

/** What keeps the sync from working: a chip, then the server's sentence. */
function SyncWarning({ problem, problemKind }: Pick<IssueSyncProps, "problem" | "problemKind">) {
  return (
    <p className="pj-sh">
      <span className="chip warn">{problemKind === "issues_write" ? "Needs Issues write" : "Not connected"}</span> {problem}
    </p>
  );
}

/** What is said under that row, only when the choice has something to say. */
export function RepoIssueSyncHint({ mode, saved, problem, problemKind }: IssueSyncProps) {
  const warning = problem ? <SyncWarning problem={problem} problemKind={problemKind} /> : null;
  if (mode === "two_way") {
    return (
      <>
        <p className="pj-sh">
          Tasks in a milestone sync with issues here, and so do their milestones.{" "}
          <b>Tasks without a milestone are never pushed.</b> New issues come in as Backlog tasks.
        </p>
        {warning}
      </>
    );
  }
  if (mode === "inbound") {
    return warning ?? <p className="pj-sh">New issues become Backlog tasks. Nothing goes back to GitHub.</p>;
  }
  if (saved !== "off") {
    return <p className="pj-sh">Sync stops when you save. Tasks keep their links to their issues.</p>;
  }
  return null;
}
