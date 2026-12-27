import { useEffect, useRef, useState } from "react";

import {
  createSkill,
  deleteSkill,
  loadAgentSkills,
  loadSkillUsage,
  loadSkills,
  setAgentSkills,
  type Skill,
} from "../api";
import Icon from "../Icon";
import PageHeader from "../PageHeader";
import DetailPane from "../components/DetailPane";
import SkillEditor, { useSkillSaves } from "../components/SkillEditor";
import { useDetailPane } from "../detailPane";
import { readSkillFile } from "../skillFile";
import { useSkillCarriers, useSkillsCopy } from "./skillsData";

/** The file a new skill starts from, so the front matter is right without being
 *  remembered. The server reads the same two lines back out. */
const SKILL_TEMPLATE = `---
name: my-skill
description: What this skill does, and when an agent should use it.
---

# My skill

Write the steps the agent should follow.
`;

const plural = (count: number, word: string) => `${count} ${word}${count === 1 ? "" : "s"}`;

/// Skills are what an agent knows: written once, attached wherever it helps.
export default function Skills({
  workspaceId,
  appSkills,
  onList,
}: {
  workspaceId: string;
  /** App's copy: the starting list. Null until App has loaded it for this workspace. */
  appSkills: Skill[] | null;
  /** The screen's list is newer than App's. */
  onList?: (list: Skill[]) => void;
}) {
  const { skills, setSkills, selected, setSelected, latest, adopt, report } = useSkillsCopy(appSkills, onList);
  const [creating, setCreating] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const { usage, setUsage, roster, setRoster } = useSkillCarriers(workspaceId, setError);
  const [busy, setBusy] = useState(false);
  const pane = useDetailPane("skills");
  const saves = useSkillSaves(latest, report, setError);

  const skill = skills.find((entry) => entry.id === selected) ?? null;
  const carried = (id: string) => usage[id] ?? [];

  async function reload(select?: string) {
    try {
      const [loaded, who, carriers] = await Promise.all([
        loadSkills(workspaceId),
        loadSkillUsage(workspaceId),
        loadAgentSkills(workspaceId),
      ]);
      adopt(loaded);
      setUsage(who);
      setRoster(carriers);
      if (select) setSelected(select);
      else if (!loaded.some((entry) => entry.id === selected)) setSelected(loaded[0]?.id ?? null);
      setError(null);
    } catch (problem) {
      setError(problem instanceof Error ? problem.message : String(problem));
    }
  }

  /// Attach or detach a skill from one agent. The whole set is sent because that
  /// is what the server replaces. The chips answer before the request does: a
  /// row that greys out mid-click reads as a failure.
  async function toggle(agentId: string, skillId: string) {
    const agent = roster.find((entry) => entry.id === agentId);
    const picked = skills.find((entry) => entry.id === skillId);
    if (!agent || !picked) return;
    const carries = agent.skills.some((entry) => entry.id === skillId);
    const next = carries
      ? agent.skills.filter((entry) => entry.id !== skillId).map((entry) => entry.id)
      : [...agent.skills.map((entry) => entry.id), skillId];
    const before = { roster, usage };
    setRoster((all) =>
      all.map((entry) =>
        entry.id !== agentId
          ? entry
          : {
              ...entry,
              skills: carries
                ? entry.skills.filter((row) => row.id !== skillId)
                : [...entry.skills, picked],
            },
      ),
    );
    setUsage((all) => ({
      ...all,
      [skillId]: carries
        ? (all[skillId] ?? []).filter((name) => name !== agent.name)
        : [...(all[skillId] ?? []), agent.name],
    }));
    try {
      await setAgentSkills(agentId, next);
      setError(null);
    } catch (problem) {
      setRoster(before.roster);
      setUsage(before.usage);
      setError(problem instanceof Error ? problem.message : String(problem));
    }
  }

  async function remove(skill: Skill) {
    // A pending write would land on a row that is about to be gone.
    saves.drop();
    setBusy(true);
    try {
      await deleteSkill(skill.id);
      setConfirmDelete(null);
      setSelected(null);
      await reload();
    } catch (problem) {
      setError(problem instanceof Error ? problem.message : String(problem));
    } finally {
      setBusy(false);
    }
  }

  // Closing unmounts the editor; the last edit must not wait on the timer.
  function closeDetail() {
    saves.flush();
    pane.close();
  }

  function edit(change: Partial<Skill>) {
    if (!skill) return;
    setSkills((all) => all.map((entry) => (entry.id === skill.id ? { ...entry, ...change } : entry)));
    saves.touch(skill.id);
  }

  return (
    <section className="screen fill">
      <PageHeader
        title="Skills"
        subtitle={plural(skills.length, "skill")}
        actions={
          <button className="primary" onClick={() => setCreating(true)}>
            <Icon name="plus" size={13} />
            New skill
          </button>
        }
      />

      {error ? <p className="error">{error}</p> : null}

      <div className={pane.open ? "skills-body" : "skills-body nodetail"}>
        <div className="skills-roster">
          <p className="skill-meta">
            Skills are shared. Put one on as many agents as you like. AGENTS.md is read on every
            run, a skill is loaded only when its description fits the task.
          </p>
          {skills.map((entry) => (
            <button
              key={entry.id}
              type="button"
              className="skill"
              aria-selected={pane.open && selected === entry.id}
              onClick={() => {
                saves.flush();
                setSelected(entry.id);
                setConfirmDelete(null);
                pane.show();
              }}
            >
              <strong className="truncate">{entry.name}</strong>
              <span className="skill-desc clamp-2">
                {entry.description || "No description yet"}
              </span>
              <span className="skill-meta truncate">
                {carried(entry.id).length ? `Used by ${carried(entry.id).join(", ")}` : "No agent uses it yet"}
              </span>
            </button>
          ))}
        </div>

        {pane.open ? (
          <DetailPane closable={pane.closable} title="Skill" label="Close Skills detail" onClose={closeDetail}>
          {skill ? (
            <SkillEditor
              skill={skill}
              roster={roster}
              usedBy={carried(skill.id)}
              status={saves.status}
              busy={busy}
              confirming={confirmDelete === skill.id}
              onEdit={edit}
              onToggle={(agentId) => void toggle(agentId, skill.id)}
              onConfirm={(asking) => setConfirmDelete(asking ? skill.id : null)}
              onDelete={() => void remove(skill)}
            />
          ) : (
            <div className="skills-pane">
              <div className="empty">
                <strong>No skills yet</strong>
                <span className="dim small">Create one to share a way of working between agents.</span>
              </div>
            </div>
          )}
          </DetailPane>
        ) : null}
      </div>

      {creating ? (
        <NewSkill
          skills={skills}
          roster={roster}
          workspaceId={workspaceId}
          onClose={() => setCreating(false)}
          onCreated={async (id) => {
            setCreating(false);
            pane.show();
            await reload(id);
          }}
        />
      ) : null}
    </section>
  );
}

/** A skill starts as a `SKILL.md`, because that is the file an agent reads. The
 *  name and description are in it, so the dialog is one textarea and a live
 *  reading of what those lines say. */
function NewSkill({
  workspaceId,
  skills,
  roster,
  onClose,
  onCreated,
}: {
  workspaceId: string;
  skills: Skill[];
  roster: { id: string; name: string; skills: Skill[] }[];
  onClose: () => void;
  onCreated: (id: string) => Promise<void>;
}) {
  const [source, setSource] = useState(SKILL_TEMPLATE);
  const [agents, setAgents] = useState<string[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const field = useRef<HTMLTextAreaElement | null>(null);

  const read = readSkillFile(source);
  const taken = read.name ? skills.some((entry) => entry.name === read.name) : false;
  const issues = taken ? [...read.issues, "Another skill already uses this name."] : read.issues;

  useEffect(() => {
    field.current?.setSelectionRange(
      SKILL_TEMPLATE.indexOf("my-skill"),
      SKILL_TEMPLATE.indexOf("my-skill") + "my-skill".length,
    );
  }, []);

  async function create() {
    setBusy(true);
    try {
      const created = await createSkill(workspaceId, read.name, read.description, source);
      // Attaching at creation is part of writing it: a skill nobody carries was
      // written for nothing.
      for (const agentId of agents) {
        const agent = roster.find((entry) => entry.id === agentId);
        if (!agent) continue;
        await setAgentSkills(agentId, [...agent.skills.map((entry) => entry.id), created.id]);
      }
      await onCreated(created.id);
    } catch (problem) {
      setError(problem instanceof Error ? problem.message : String(problem));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="dialog" role="dialog" aria-modal="true" onClick={onClose}>
      <div
        className="dialog-card"
        onClick={(event) => {
          event.stopPropagation();
        }}
      >
        <header className="row spread">
          <h2>New skill</h2>
          <button className="ghost" onClick={onClose} aria-label="Close">
            <Icon name="close" size={14} />
          </button>
        </header>

        <div className="field">
          <span className="field-label">SKILL.md</span>
          <textarea
            ref={field}
            className="mono skill-file"
            rows={12}
            spellCheck={false}
            value={source}
            autoFocus
            onChange={(event) => setSource(event.target.value)}
            onDragOver={(event) => event.preventDefault()}
            onDrop={(event) => {
              event.preventDefault();
              const file = event.dataTransfer.files[0];
              if (file) void file.text().then(setSource);
            }}
          />
          <p className="dim small">Drop a skill file here to read it instead of typing one.</p>
        </div>

        {issues.length ? (
          <ul className="skill-issues" role="alert">
            {issues.map((issue) => (
              <li key={issue}>{issue}</li>
            ))}
          </ul>
        ) : (
          <span className="chip ok">
            <Icon name="check" size={12} />
            {read.name}
          </span>
        )}

        <div className="field">
          <span className="field-label" id="skill-give">
            Give it to
          </span>
          <div className="tgl-group" role="group" aria-labelledby="skill-give">
            {roster.map((agent) => {
              const on = agents.includes(agent.id);
              return (
                <button
                  key={agent.id}
                  type="button"
                  className="tgl"
                  aria-pressed={on}
                  onClick={() =>
                    setAgents(on ? agents.filter((id) => id !== agent.id) : [...agents, agent.id])
                  }
                >
                  {agent.name}
                </button>
              );
            })}
          </div>
        </div>

        {error ? <p className="error">{error}</p> : null}

        <div className="row">
          <button className="primary" disabled={busy || issues.length > 0} onClick={() => void create()}>
            Create skill
          </button>
          <button className="ghost" disabled={busy} onClick={onClose}>
            Cancel
          </button>
        </div>
      </div>
    </div>
  );
}
