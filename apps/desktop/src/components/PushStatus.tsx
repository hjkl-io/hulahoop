import { useSyncExternalStore } from "react";
import { onPushChange, pushState, wantPush, type PushState } from "../pushState";
import { isMobileShell } from "../shell";
import { Group, GroupRow } from "./GroupList";

/** What the row says under its title. */
export function pushLine(state: PushState): string {
  switch (state.kind) {
    case "checking":
      return "Checking…";
    case "on":
      return "On for this device.";
    case "not_asked":
      return "Off. Hulahoop asks the first time a task is running.";
    case "refused":
      return "Off. Allow notifications for Hulahoop in this device's Settings app.";
    case "failed":
      return `Off: ${state.reason}.`;
  }
}

/** The button a state offers, if any: asking for the first time, or trying again after a failure. */
function action(state: PushState): string | null {
  if (state.kind === "not_asked") return "Turn on";
  return state.kind === "failed" ? "Try again" : null;
}

/**
 * Whether push notifications reach this device, and why not when they do
 * not, with the means to turn them on or try again. Shown under the mobile
 * shell only: the Mac app has no push.
 */
export default function PushStatus() {
  const state = useSyncExternalStore(onPushChange, pushState);
  if (!isMobileShell()) return null;
  const label = action(state);

  return (
    <Group title="Notifications">
      <GroupRow
        title="Push notifications"
        sub={pushLine(state)}
        trail={label ? <button type="button" className="secondary" onClick={wantPush}>{label}</button> : null}
      />
    </Group>
  );
}
