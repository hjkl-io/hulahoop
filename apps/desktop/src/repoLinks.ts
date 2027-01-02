import type { NewRepo, Repo } from "./api";

/** A repository in the project dialog: `id` is set once it exists on the server. */
export interface DraftRepo extends NewRepo {
  id?: string;
  /** Unlinked in this dialog; it stays listed, and Save unlinks it. Only a saved repository is ever removed. */
  removed?: boolean;
  /** How its issues are synced, as the person chose it here: `off`, `two_way` or `inbound`. */
  issueSync: string;
}

/**
 * Unlinks the entry at `index`. A saved repository stays in place, marked
 * removed, so the person can undo it before Save; one linked in this dialog
 * has nothing on the server to undo and is dropped.
 */
export function unlinkAt(repos: DraftRepo[], index: number): DraftRepo[] {
  if (repos[index]?.id === undefined) return repos.filter((_, at) => at !== index);
  return repos.map((repo, at) => (at === index ? { ...repo, removed: true } : repo));
}

/** Puts back the removed entry at `index`, with its id and every field it had. */
export function restoreAt(repos: DraftRepo[], index: number): DraftRepo[] {
  return repos.map((repo, at) => (at === index ? { ...repo, removed: false } : repo));
}

/**
 * Links `repo`. When the same url was removed in this dialog, that entry comes
 * back instead, so Save neither unlinks nor adds the repository.
 */
export function linkOrRestore(repos: DraftRepo[], repo: DraftRepo): DraftRepo[] {
  const index = repos.findIndex((entry) => entry.removed && entry.remoteUrl === repo.remoteUrl);
  return index === -1 ? [...repos, repo] : restoreAt(repos, index);
}

/** Whether `url` is linked and not removed. */
export function isLinked(repos: DraftRepo[], url: string): boolean {
  return repos.some((repo) => !repo.removed && repo.remoteUrl === url);
}

/** How many repositories stay linked after Save. */
export function linkedCount(repos: DraftRepo[]): number {
  return repos.filter((repo) => !repo.removed).length;
}

/** What a row's "Sync issues" shows: the mode chosen here beside what the server has, which is nothing until Save. */
export function syncProps(
  draft: DraftRepo,
  stored?: Pick<Repo, "issueSync" | "issueSyncProblem" | "issueSyncProblemKind">,
) {
  return {
    mode: draft.issueSync,
    saved: stored?.issueSync ?? "off",
    problem: stored?.issueSyncProblem,
    problemKind: stored?.issueSyncProblemKind,
  };
}

/** The modes Save has to send: each saved repository whose mode is not the stored one. */
export function syncChanges(
  drafts: DraftRepo[],
  stored: { id: string; issueSync?: string }[],
): { id: string; mode: string }[] {
  return drafts.flatMap(({ id, issueSync, removed }) => {
    if (removed || id === undefined) return [];
    const before = stored.find((repo) => repo.id === id)?.issueSync ?? "off";
    return before === issueSync ? [] : [{ id, mode: issueSync }];
  });
}

/**
 * Gives each draft the id the server made for it, matched by name: the server
 * may rewrite a url, and it promises no order.
 */
export function withCreatedIds(drafts: DraftRepo[], created: { id: string; name: string }[]): DraftRepo[] {
  const left = [...created];
  return drafts.map((draft) => {
    const at = draft.removed ? -1 : left.findIndex((repo) => repo.name === draft.name);
    return at === -1 ? draft : { ...draft, id: left.splice(at, 1)[0].id };
  });
}
