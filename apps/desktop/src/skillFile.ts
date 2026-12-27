/** A skill's name: lowercase words joined by hyphens. It is the skill's directory. */
export const NAME_RULE = /^[a-z0-9]+(-[a-z0-9]+)*$/;

/** What a pasted `SKILL.md` says about itself, and what stops it being saved.
 *  The server applies the same rules; this copy exists so the dialog can say it
 *  while you type. */
export function readSkillFile(text: string) {
  const issues: string[] = [];
  let name = "";
  let description = "";
  const front = /^---\r?\n([\s\S]*?)\r?\n---/.exec(text);
  if (!front) {
    issues.push("Start the file with a --- block that has a name and a description.");
  } else {
    for (const line of front[1].split("\n")) {
      const at = line.indexOf(":");
      if (at < 0) continue;
      const key = line.slice(0, at).trim();
      const value = line
        .slice(at + 1)
        .trim()
        .replace(/^["']|["']$/g, "");
      if (key === "name") name = value;
      else if (key === "description") description = value;
    }
  }
  if (front && !name) issues.push("Add a name: line.");
  else if (name && !NAME_RULE.test(name))
    issues.push("Write the name in lowercase words joined by hyphens, like tests-first.");
  if (front && !description)
    issues.push("Add a description: line. Agents read it to decide when to load the skill.");
  return { name, description, issues };
}
