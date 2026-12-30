/**
 * The Notifications group in Settings: shown under the mobile shell only,
 * with one line per state of registration and a button where the person can
 * act on it.
 */
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { pushState, pushWanted, resetPushState, setPushState } from "../pushState";
import { loadShell } from "../shell";
import PushStatus, { pushLine } from "./PushStatus";

const shellWindow = window as unknown as { __TAURI_INTERNALS__?: { invoke: ReturnType<typeof vi.fn> } };

async function useShell(kind: "mobile" | "desktop") {
  shellWindow.__TAURI_INTERNALS__ = {
    invoke: vi.fn((command: string) =>
      command === "shell_info" && kind === "mobile" ? Promise.resolve({ kind: "mobile" }) : Promise.reject(new Error("not found")),
    ),
  };
  await loadShell();
}

beforeEach(async () => {
  resetPushState();
  await useShell("mobile");
});
afterEach(async () => {
  cleanup();
  await useShell("desktop");
  delete shellWindow.__TAURI_INTERNALS__;
});

describe("pushLine", () => {
  it("words each state, with the reason of a failure", () => {
    expect(pushLine({ kind: "checking" })).toBe("Checking…");
    expect(pushLine({ kind: "on" })).toBe("On for this device.");
    expect(pushLine({ kind: "not_asked" })).toBe("Off. Hulahoop asks the first time a task is running.");
    expect(pushLine({ kind: "refused" })).toBe("Off. Allow notifications for Hulahoop in this device's Settings app.");
    expect(pushLine({ kind: "failed", reason: "the server answered 403" })).toBe("Off: the server answered 403.");
  });
});

describe("PushStatus", () => {
  it("shows nothing outside the mobile shell", async () => {
    await useShell("desktop");
    const { container } = render(<PushStatus />);
    expect(container.textContent).toBe("");
  });

  it("shows the state and follows it as it changes, with no button while on", () => {
    render(<PushStatus />);
    expect(screen.getByRole("heading", { name: "Notifications" })).toBeTruthy();
    expect(screen.getByText("Checking…")).toBeTruthy();
    act(() => setPushState({ kind: "on" }));
    expect(screen.getByText("On for this device.")).toBeTruthy();
    expect(screen.queryByRole("button")).toBeNull();
  });

  it("offers Turn on before the app has asked, and asks on a press", () => {
    setPushState({ kind: "not_asked" });
    render(<PushStatus />);
    fireEvent.click(screen.getByRole("button", { name: "Turn on" }));
    expect(pushWanted()).toBe(1);
    expect(pushState()).toEqual({ kind: "checking" });
  });

  it("offers Try again after a failure, and nothing after a refusal", () => {
    setPushState({ kind: "failed", reason: "Timeout waiting for device token" });
    render(<PushStatus />);
    expect(screen.getByText("Off: Timeout waiting for device token.")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(pushWanted()).toBe(1);
    act(() => setPushState({ kind: "refused" }));
    expect(screen.queryByRole("button")).toBeNull();
  });
});
