import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from "react";
import type { IssueSummary } from "./api";
import {
  deviceToken,
  hasRunningTask,
  loadPushPlugin,
  permissionGranted,
  PUSH_ASKED_KEY,
  pushEnvironment,
  pushStep,
  registerDevice,
  registrationBody,
  tapTarget,
  type Tap,
  type TapTarget,
} from "./push";
import { onPushChange, pushWanted, setPushState, type PushState } from "./pushState";
import { isMobileShell } from "./shell";
import { onSoundsChange, soundsOn } from "./sounds";

interface Props {
  /** The workspace whose list `issues` is; null while connecting, signed out or switching. */
  workspaceId: string | null;
  issues: IssueSummary[];
  /** Called with where a tapped notification leads. */
  onOpen: (target: TapTarget) => void;
}

/**
 * Push notifications under the mobile shell: registers the device for the
 * workspace on screen, asks for permission the first time a task runs, and
 * routes a tapped notification once the list is loaded. `openId` is the Inbox
 * item a tap asked for, until `opened` says it was shown. Outside the mobile
 * shell it does nothing and never loads the plugin.
 */
export function usePush({ workspaceId, issues, onOpen }: Props): { openId: string | null; opened: () => void } {
  const { pending, clear } = useTapListener();
  const [openId, setOpenId] = useState<string | null>(null);
  const onOpenNow = useRef(onOpen);

  useEffect(() => {
    onOpenNow.current = onOpen;
  }, [onOpen]);

  useEffect(() => {
    if (!pending || !workspaceId) return;
    clear();
    // Not dropped when the list changes meanwhile: the tap is already cleared, so this is its only route.
    void tapTarget(pending, issues).then((target) => {
      if (!target) return;
      if (target.view === "inbox") setOpenId(target.openId);
      onOpenNow.current(target);
    });
  }, [pending, clear, workspaceId, issues]);

  useRegistration(workspaceId, hasRunningTask(issues));

  const opened = useCallback(() => setOpenId(null), []);
  return { openId, opened };
}

/** The tap waiting to be routed, listened for from the first render so a tap that started the app is kept. */
function useTapListener(): { pending: Tap | null; clear: () => void } {
  const [pending, setPending] = useState<Tap | null>(null);

  useEffect(() => {
    if (!isMobileShell()) return;
    let gone = false;
    let stop: (() => void) | null = null;
    void loadPushPlugin()
      .then((push) => push?.onNotificationClicked(setPending))
      .then((listener) => {
        if (!listener) return;
        stop = () => void listener.unregister();
        if (gone) stop();
      })
      .catch(() => undefined);
    return () => {
      gone = true;
      stop?.();
    };
  }, []);

  const clear = useCallback(() => setPending(null), []);
  return { pending, clear };
}

/**
 * Sends the device to the server whenever the workspace, the token or the
 * Sounds switch changes, or the person asks in Settings, and only a body the
 * server has not accepted already. The plugin and the shell are asked again
 * on every run, so a new token is picked up; a result that arrives after the
 * inputs changed is dropped. How it ended is kept for Settings.
 */
function useRegistration(workspaceId: string | null, running: boolean): void {
  const sound = useSyncExternalStore(onSoundsChange, soundsOn);
  const wanted = useSyncExternalStore(onPushChange, pushWanted);
  const accepted = useRef<string | null>(null);
  const answered = useRef(0);

  useEffect(() => {
    if (!isMobileShell()) return;
    if (!workspaceId) {
      // Forgotten on sign-out and while switching, so the next sign-in registers again.
      accepted.current = null;
      return;
    }
    let stale = false;
    // Only the run a press in Settings started asks without a running task; later runs follow the usual rule.
    const asking = wanted !== answered.current;
    answered.current = wanted;
    void register({ workspaceId, running, sound, asking, accepted: accepted.current }, () => stale).then((end) => {
      if (stale || !end) return;
      if (end.accepted) accepted.current = end.accepted;
      setPushState(end.state);
    });
    return () => {
      stale = true;
    };
  }, [workspaceId, running, sound, wanted]);
}

interface Attempt {
  workspaceId: string;
  running: boolean;
  sound: boolean;
  /** The person asked in Settings, so permission is asked for with no task running. */
  asking: boolean;
  /** The body the server accepted last, not sent again. */
  accepted: string | null;
}

/** One registration, start to end: how it stands afterwards, and the body the server accepted. Null once `stale`. */
async function register(attempt: Attempt, stale: () => boolean): Promise<{ state: PushState; accepted?: string } | null> {
  const push = await loadPushPlugin();
  if (stale()) return null;
  if (!push) return { state: { kind: "failed", reason: "the notifications plugin did not load" } };
  const asked = localStorage.getItem(PUSH_ASKED_KEY) !== null;
  const granted = await permissionGranted(push);
  const step = pushStep({ granted, asked: asked && !attempt.asking, running: attempt.running || attempt.asking });
  if (stale()) return null;
  if (step === "nothing") return { state: { kind: asked ? "refused" : "not_asked" } };
  const [result, environment] = await Promise.all([deviceToken(push, step), pushEnvironment()]);
  if (stale()) return null;
  if ("refused" in result) return { state: { kind: "refused" } };
  if ("reason" in result) return { state: { kind: "failed", reason: result.reason } };
  const body = registrationBody({ workspace: attempt.workspaceId, token: result.token, environment, sound: attempt.sound });
  const key = JSON.stringify(body);
  if (key === attempt.accepted) return { state: { kind: "on" } };
  const refusal = await registerDevice(body);
  return refusal ? { state: { kind: "failed", reason: refusal } } : { state: { kind: "on" }, accepted: key };
}
