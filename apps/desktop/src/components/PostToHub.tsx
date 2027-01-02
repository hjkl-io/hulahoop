import Icon from "../Icon";
import "./PostToHub.css";

/** The comment box's offer to post the comment to the task's GitHub issue as well. */
export default function PostToHub({ checked, onChange }: { checked: boolean; onChange: (next: boolean) => void }) {
  return (
    <label className="post-to-hub">
      <input type="checkbox" checked={checked} onChange={(event) => onChange(event.target.checked)} />
      <Icon name="github" size={12} />
      Also post to GitHub
    </label>
  );
}
