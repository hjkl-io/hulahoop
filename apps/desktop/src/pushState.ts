/**
 * What became of push notifications on this device, for Settings to show.
 * Registration is silent everywhere else, so this is the one place a person
 * can read why no notification arrives. Kept in memory: it is found out again
 * each time the app starts.
 */

/** How registration stands: not looked at yet, on, never asked, refused by the person, or failed with a reason. */
export type PushState =
  | { kind: "checking" }
  | { kind: "on" }
  | { kind: "not_asked" }
  | { kind: "refused" }
  | { kind: "failed"; reason: string };

let state: PushState = { kind: "checking" };
let wanted = 0;
const listeners = new Set<() => void>();

const tell = () => {
  for (const listener of listeners) listener();
};

/** How registration stands now. */
export function pushState(): PushState {
  return state;
}

/** Keeps how registration stands and tells every listener. */
export function setPushState(next: PushState): void {
  state = next;
  tell();
}

/** How many times the person asked for notifications in Settings; a change makes the app register again. */
export function pushWanted(): number {
  return wanted;
}

/** The person asks for notifications in Settings: the app asks for permission, or tries again. */
export function wantPush(): void {
  wanted += 1;
  state = { kind: "checking" };
  tell();
}

/** Calls `listener` on every change, and returns the means to stop. */
export function onPushChange(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Back to the start, for a test. */
export function resetPushState(): void {
  state = { kind: "checking" };
  wanted = 0;
  tell();
}

/** The reason in a failure the plugin or the network gave, as one line. */
export function reasonOf(error: unknown): string {
  if (typeof error === "string" && error.trim()) return error.trim();
  if (error instanceof Error && error.message) return error.message;
  try {
    return JSON.stringify(error) ?? "unknown";
  } catch {
    return "unknown";
  }
}
