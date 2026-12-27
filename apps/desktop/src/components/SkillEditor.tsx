import { useEffect, useRef, useState } from "react";

import { updateSkill, type Skill } from "../api";
import type { Carrier } from "../screens/skillsData";
import { NAME_RULE, readSkillFile } from "../skillFile";
import { RichText } from "./prose";
import { plural } from "./TaskBits";

/** Where the pane's write stands; the badge beside SKILL.md words it. */
export type SaveStatus = "idle" | "saving" | "saved" | "error";

/**
 * "Saves as you type" for the Skills screen: a pause in typing writes, and so
 * does leaving the skill for another one.
 */
export function useSkillSaves(
  latest: { readonly current: Skill[] },
  report: () => void,
  fail: (reason: string | null) => void,
) {
  const [status, setStatus] = useState<SaveStatus>("idle");
  const timer = useRef<number | null>(null);
  const unsaved = useRef<string | null>(null);

  /// Write one skill back. A broken name stops the write and leaves the reason
  /// under the field, so the badge says "not saved" instead of failing silently.
  async function persist(id: string) {
    const entry = latest.current.find((row) => row.id === id);
    unsaved.current = null;
    if (!entry) return;
    // The name is the skill's directory, so it is normalised the way the server
    // normalises it and nothing else is gated: a missing description is a note
    // under the field, not a reason to hold back the body.
    const name = entry.name.trim().toLowerCase().replace(/\s+/g, "-");
    if (!NAME_RULE.test(name)) {
      setStatus("idle");
      return;
    }
    setStatus("saving");
    report();
    try {
      await updateSkill(id, {
        name,
        description: entry.description,
        source: entry.source,
      });
      report();
      setStatus("saved");
      fail(null);
    } catch (problem) {
      setStatus("error");
      fail(problem instanceof Error ? problem.message : String(problem));
    }
  }

  function schedule(id: string) {
    unsaved.current = id;
    if (timer.current) window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => {
      timer.current = null;
      void persist(id);
    }, 700);
  }

  /// Write now, because the pane is about to show another skill.
  function flush() {
    if (timer.current) {
      window.clearTimeout(timer.current);
      timer.current = null;
    }
    const pending = unsaved.current;
    if (pending) void persist(pending);
  }

  // A closed window is not a reason to lose the last thing typed.
  useEffect(() => {
    return () => {
      if (timer.current) window.clearTimeout(timer.current);
      const pending = unsaved.current;
      if (pending) void persist(pending);
    };
    // `persist` reads only refs, the stable callbacks of `useSkillsCopy` and a state setter.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  /// A skill's text changed: back to idle and start the wait.
  function touch(id: string) {
    setStatus("idle");
    schedule(id);
  }

  /// Forget the pending write: its row is about to be gone.
  function drop() {
    if (timer.current) window.clearTimeout(timer.current);
    timer.current = null;
    unsaved.current = null;
  }

  return { status, touch, flush, drop };
}

/** The right-hand pane of Skills: who uses the skill, its fields, its text and its delete. */
export default function SkillEditor({
  skill,
  roster,
  usedBy,
  status,
  busy,
  confirming,
  onEdit,
  onToggle,
  onConfirm,
  onDelete,
}: {
  skill: Skill;
  roster: Carrier[];
  /** Names of the agents that carry this skill. */
  usedBy: string[];
  status: SaveStatus;
  /** A delete is on its way. */
  busy: boolean;
  /** The delete question is showing. */
  confirming: boolean;
  onEdit: (change: Partial<Skill>) => void;
  onToggle: (agentId: string) => void;
  onConfirm: (asking: boolean) => void;
  onDelete: () => void;
}) {
  const issues = readSkillFile(`---\nname: ${skill.name}\ndescription: ${skill.description}\n---\n`).issues;

  return (
    <div className="skills-pane">
      <div>
        <h2>{skill.name}</h2>
        {skill.description ? <p className="skill-desc title">{skill.description}</p> : null}
        {issues.length ? (
          <ul className="skill-issues" role="alert">
            {issues.map((issue) => (
              <li key={issue}>{issue}</li>
            ))}
          </ul>
        ) : null}
      </div>

      <div className="field">
        <div className="row spread">
          <span className="field-label" id={`skill-used-${skill.id}`}>
            Used by
          </span>
          <span className="skill-meta">
            {usedBy.length} of {roster.length} agents
          </span>
        </div>
        <div className="tgl-group" role="group" aria-labelledby={`skill-used-${skill.id}`}>
          {roster.map((agent) => {
            const carries = agent.skills.some((picked) => picked.id === skill.id);
            return (
              <button
                key={agent.id}
                type="button"
                className="tgl"
                aria-pressed={carries}
                onClick={() => onToggle(agent.id)}
              >
                {agent.name}
              </button>
            );
          })}
        </div>
        <p className="skill-meta">
          Edit the text once and every agent that uses this skill gets the change.
        </p>
      </div>

      <div className="field">
        <span className="field-label">Name</span>
        <input type="text" value={skill.name} onChange={(event) => onEdit({ name: event.target.value })} />
      </div>
      <div className="field">
        <span className="field-label">Description</span>
        <input
          type="text"
          placeholder="one line: the task it fits"
          value={skill.description}
          onChange={(event) => onEdit({ description: event.target.value })}
        />
      </div>
      <div className="field">
        <div className="row spread">
          <span className="field-label">SKILL.md</span>
          <span className={status === "error" ? "skill-meta bad" : "skill-meta"}>
            {status === "saving"
              ? "Saving…"
              : status === "saved"
                ? "Saved"
                : status === "error"
                  ? "Not saved"
                  : "Saves as you type"}
          </span>
        </div>
        <RichText
          value={skill.source}
          ariaLabel={`${skill.name} body`}
          placeholder="The knowledge itself, in markdown."
          minHeight={320}
          onChange={(source) => onEdit({ source })}
        />
      </div>
      <div className="row">
        {confirming ? null : (
          <button className="ghost" disabled={busy} onClick={() => onConfirm(true)}>
            Delete skill
          </button>
        )}
      </div>
      {confirming ? (
        <div className="review-bar" role="alert">
          <span className="od-fill">
            <strong>Delete “{skill.name}”?</strong>{" "}
            {usedBy.length
              ? `${plural(usedBy.length, "agent")} will lose it.`
              : "No agent uses it."}
          </span>
          <button className="ghost" onClick={() => onConfirm(false)}>
            Cancel
          </button>
          <button className="danger" disabled={busy} onClick={() => onDelete()}>
            Delete
          </button>
        </div>
      ) : null}
    </div>
  );
}
