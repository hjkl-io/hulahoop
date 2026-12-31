import Select from "./Select";
import "./RepoIssueSync.css";

const MODES = [
  { value: "off", label: "Off" },
  { value: "inbound", label: "Inbound only" },
];

interface IssueSyncProps {
  /** The mode chosen in the dialog. */
  mode: string;
  /** The mode the server has; `off` for a repository it does not have yet. */
  saved: string;
  /** Why the repository's issues could not be read, in the server's words. */
  problem?: string | null;
}

/** The "Sync issues" dropdown on a repository's row in the project dialog. */
export function RepoIssueSync({ mode, onChange }: IssueSyncProps & { onChange: (mode: string) => void }) {
  return <Select label="Sync issues" value={mode} options={MODES} onChange={onChange} />;
}

/** The line under that row, only when the choice has something to say. */
export function RepoIssueSyncHint({ mode, saved, problem }: IssueSyncProps) {
  if (mode === "inbound" && problem) {
    return (
      <p className="pj-sh">
        <span className="chip warn">Not connected</span> {problem}
      </p>
    );
  }
  if (mode === "inbound") return <p className="pj-sh">New issues become Backlog tasks. Nothing goes back to GitHub.</p>;
  if (saved === "inbound") {
    return <p className="pj-sh">Sync stops when you save. Tasks keep their links to their issues.</p>;
  }
  return null;
}
