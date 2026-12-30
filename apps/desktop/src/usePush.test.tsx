/**
 * The hook App mounts for push notifications, with the plugin mocked: when it
 * asks for permission, what it sends `PUT /auth/device` and when it sends it
 * again, and where a tapped notification leads once the list is loaded.
 */
import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from "vitest";
import type { IssueSummary } from "./api";

const plugin = vi.hoisted(() => ({
  isPermissionGranted: vi.fn(),
  registerForPushNotifications: vi.fn(),
  onNotificationClicked: vi.fn(),
}));
vi.mock("@choochmeque/tauri-plugin-notifications-api", () => plugin);

const SERVER = { url: "https://server.example", token: "session-token" };
const api = vi.hoisted(() => ({ connect: vi.fn(), savedRemote: vi.fn() }));
vi.mock("./api", async (importOriginal) => ({ ...(await importOriginal<typeof import("./api")>()), ...api }));
const lookup = vi.hoisted(() => ({ loadIssueStatus: vi.fn() }));
vi.mock("./issueStatus", () => lookup);

import { PUSH_ASKED_KEY, TOKEN_WAIT_MS, type TapTarget } from "./push";
import { pushState, resetPushState, wantPush } from "./pushState";
import { loadShell } from "./shell";
import { setSoundsOn } from "./sounds";
import { usePush } from "./usePush";

type Bridge = { invoke: ReturnType<typeof vi.fn> };
type Tap = { id: number; data?: Record<string, string> };
const shellWindow = window as unknown as { __TAURI_INTERNALS__?: Bridge };

const task = (number: number, status: string): IssueSummary =>
  ({ id: `t${number}`, key: `HUL-${number}`, number, title: `Task ${number}`, status, moves: [] }) as unknown as IssueSummary;
const idle = [task(1, "todo")];
// The app's list leaves finished tasks out, as it does on the phone.
const running = [task(1, "in_progress")];

let fetchMock: ReturnType<typeof vi.fn>;
let tapListener: ((tap: Tap) => void) | null;

/** Every `PUT /auth/device` body, in order. */
const puts = () =>
  fetchMock.mock.calls
    .filter(([url, init]) => String(url).endsWith("/auth/device") && init?.method === "PUT")
    .map(([, init]) => JSON.parse(init.body as string));

async function settle() {
  for (let i = 0; i < 8; i += 1) {
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
  }
}

async function useShell(kind: "mobile" | "desktop") {
  shellWindow.__TAURI_INTERNALS__ = {
    invoke: vi.fn((command: string) => {
      if (command === "shell_info" && kind === "mobile") return Promise.resolve({ kind: "mobile" });
      if (command === "push_environment" && kind === "mobile") return Promise.resolve("sandbox");
      if (command === "set_dock_badge") return Promise.resolve(null);
      return Promise.reject(new Error(`Command ${command} not found`));
    }),
  };
  await loadShell();
}

type OnOpen = (target: TapTarget) => void;
type Props = { workspaceId: string | null; issues: IssueSummary[]; onOpen: Mock<OnOpen> };

function mount(initial: Partial<Props> = {}) {
  const props: Props = { workspaceId: "w1", issues: idle, onOpen: vi.fn<OnOpen>(), ...initial };
  const hook = renderHook((p: Props) => usePush(p), { initialProps: props });
  return { ...hook, props };
}

beforeEach(async () => {
  localStorage.clear();
  resetPushState();
  tapListener = null;
  api.connect.mockResolvedValue({ ...SERVER, dataDir: "", label: "server.example" });
  api.savedRemote.mockReturnValue(SERVER);
  lookup.loadIssueStatus.mockReset().mockImplementation(async (id: string) => (id === "t2" ? "done" : null));
  plugin.isPermissionGranted.mockReset().mockResolvedValue(false);
  plugin.registerForPushNotifications.mockReset().mockResolvedValue("abc123");
  plugin.onNotificationClicked.mockReset().mockImplementation(async (listener: (tap: Tap) => void) => {
    tapListener = listener;
    return { unregister: vi.fn() };
  });
  fetchMock = vi.fn().mockResolvedValue(new Response(null, { status: 204 }));
  vi.stubGlobal("fetch", fetchMock);
  await useShell("mobile");
});
afterEach(async () => {
  vi.unstubAllGlobals();
  await useShell("desktop");
  delete shellWindow.__TAURI_INTERNALS__;
});

describe("usePush outside the mobile shell", () => {
  it("never touches the plugin or the server under the desktop shell", async () => {
    await useShell("desktop");
    mount({ issues: running });
    await settle();
    expect(plugin.isPermissionGranted).not.toHaveBeenCalled();
    expect(plugin.registerForPushNotifications).not.toHaveBeenCalled();
    expect(plugin.onNotificationClicked).not.toHaveBeenCalled();
    expect(puts()).toEqual([]);
  });
});

describe("usePush: asking for permission", () => {
  it("does not ask at start with nothing running", async () => {
    mount({ issues: idle });
    await settle();
    expect(plugin.registerForPushNotifications).not.toHaveBeenCalled();
    expect(localStorage.getItem(PUSH_ASKED_KEY)).toBeNull();
    expect(puts()).toEqual([]);
  });

  it("asks once when a task runs, keeps that it asked, and registers once allowed", async () => {
    let allowed = false;
    plugin.isPermissionGranted.mockImplementation(async () => allowed);
    plugin.registerForPushNotifications.mockImplementation(async () => {
      allowed = true;
      return "abc123";
    });
    const { rerender, props } = mount({ issues: idle });
    await settle();
    rerender({ ...props, issues: running });
    await settle();
    expect(plugin.registerForPushNotifications).toHaveBeenCalledTimes(1);
    expect(localStorage.getItem(PUSH_ASKED_KEY)).not.toBeNull();
    expect(puts()).toHaveLength(1);
    rerender({ ...props, issues: [...running] });
    await settle();
    expect(plugin.registerForPushNotifications).toHaveBeenCalledTimes(1);
  });

  it("never asks again after a refusal, and tells the server nothing", async () => {
    const first = mount({ issues: running });
    await settle();
    expect(plugin.registerForPushNotifications).toHaveBeenCalledTimes(1);
    expect(puts()).toEqual([]);
    first.unmount();
    mount({ issues: running });
    await settle();
    expect(plugin.registerForPushNotifications).toHaveBeenCalledTimes(1);
    expect(puts()).toEqual([]);
  });
});

describe("usePush: registering the device", () => {
  beforeEach(() => plugin.isPermissionGranted.mockResolvedValue(true));

  it("sends the workspace, Apple, the token, the shell's APNs host and the Sounds switch with the session", async () => {
    mount({ issues: idle });
    await settle();
    expect(plugin.registerForPushNotifications).toHaveBeenCalled();
    const [url, init] = fetchMock.mock.calls.find(([u]) => String(u).endsWith("/auth/device"))!;
    expect(url).toBe(`${SERVER.url}/auth/device`);
    expect(init.method).toBe("PUT");
    expect(init.headers).toMatchObject({ authorization: `Bearer ${SERVER.token}`, "content-type": "application/json" });
    expect(puts()).toEqual([{ workspace: "w1", platform: "apple", token: "abc123", environment: "sandbox", sound: true }]);
  });

  it("sends nothing again for an unchanged body", async () => {
    const { rerender, props } = mount({ issues: idle });
    await settle();
    rerender({ ...props, issues: [...idle] });
    await settle();
    expect(puts()).toHaveLength(1);
  });

  it("sends again for another workspace, and after a sign-out and sign-in", async () => {
    const { rerender, props } = mount();
    await settle();
    rerender({ ...props, workspaceId: "w2" });
    await settle();
    expect(puts().map((body) => body.workspace)).toEqual(["w1", "w2"]);
    rerender({ ...props, workspaceId: null });
    await settle();
    rerender({ ...props, workspaceId: "w2" });
    await settle();
    expect(puts().map((body) => body.workspace)).toEqual(["w1", "w2", "w2"]);
  });

  it("sends again when the Sounds switch flips", async () => {
    mount();
    await settle();
    act(() => setSoundsOn(false));
    await settle();
    expect(puts().map((body) => body.sound)).toEqual([true, false]);
  });

  it("ignores a server that refuses or cannot be reached", async () => {
    fetchMock.mockResolvedValueOnce(new Response("not found", { status: 404 }));
    const { rerender, props, result } = mount();
    await settle();
    fetchMock.mockRejectedValueOnce(new TypeError("Failed to fetch"));
    rerender({ ...props, workspaceId: "w2" });
    await settle();
    expect(puts()).toHaveLength(2);
    expect(result.current.openId).toBeNull();
  });
});

describe("usePush: what Settings is told", () => {
  it("says never asked while nothing runs, and refused once the person said no", async () => {
    const { rerender, props } = mount({ issues: idle });
    await settle();
    expect(pushState()).toEqual({ kind: "not_asked" });
    rerender({ ...props, issues: running });
    await settle();
    expect(pushState()).toEqual({ kind: "refused" });
  });

  it("says on once the server accepted the device, and again for an unchanged body", async () => {
    plugin.isPermissionGranted.mockResolvedValue(true);
    const { rerender, props } = mount();
    await settle();
    expect(pushState()).toEqual({ kind: "on" });
    rerender({ ...props, issues: running });
    await settle();
    expect(puts()).toHaveLength(1);
    expect(pushState()).toEqual({ kind: "on" });
  });

  it("gives the plugin's own reason when it hands over no token", async () => {
    plugin.isPermissionGranted.mockResolvedValue(true);
    plugin.registerForPushNotifications.mockRejectedValue("Timeout waiting for device token");
    mount();
    await settle();
    expect(pushState()).toEqual({ kind: "failed", reason: "Timeout waiting for device token" });
    expect(puts()).toEqual([]);
  });

  it("gives the server's status when it refuses, and says so when it cannot be reached", async () => {
    plugin.isPermissionGranted.mockResolvedValue(true);
    fetchMock.mockResolvedValueOnce(new Response("no", { status: 403 }));
    const { rerender, props } = mount();
    await settle();
    expect(pushState()).toEqual({ kind: "failed", reason: "the server answered 403" });
    fetchMock.mockRejectedValueOnce(new TypeError("Failed to fetch"));
    rerender({ ...props, workspaceId: "w2" });
    await settle();
    expect(pushState()).toEqual({ kind: "failed", reason: "the server could not be reached (Failed to fetch)" });
  });

  it("fails when a device with permission never answers", async () => {
    vi.useFakeTimers();
    try {
      plugin.isPermissionGranted.mockResolvedValue(true);
      plugin.registerForPushNotifications.mockReturnValue(new Promise(() => undefined));
      mount();
      await act(async () => {
        await vi.advanceTimersByTimeAsync(TOKEN_WAIT_MS + 1);
      });
      expect(pushState()).toEqual({ kind: "failed", reason: "no device token after 20 seconds" });
    } finally {
      vi.useRealTimers();
    }
  });
});

describe("usePush: asked for in Settings", () => {
  it("asks with nothing running, and registers once allowed", async () => {
    let allowed = false;
    plugin.isPermissionGranted.mockImplementation(async () => allowed);
    plugin.registerForPushNotifications.mockImplementation(async () => {
      allowed = true;
      return "abc123";
    });
    mount({ issues: idle });
    await settle();
    expect(plugin.registerForPushNotifications).not.toHaveBeenCalled();
    act(() => wantPush());
    await settle();
    expect(plugin.registerForPushNotifications).toHaveBeenCalledTimes(1);
    expect(puts()).toHaveLength(1);
    expect(pushState()).toEqual({ kind: "on" });
  });

  it("tries again after a failure, and sends the device when the server takes it", async () => {
    plugin.isPermissionGranted.mockResolvedValue(true);
    fetchMock.mockResolvedValueOnce(new Response("no", { status: 500 }));
    mount();
    await settle();
    expect(pushState().kind).toBe("failed");
    act(() => wantPush());
    await settle();
    expect(puts()).toHaveLength(2);
    expect(pushState()).toEqual({ kind: "on" });
  });

  it("asks only on the press: a later change after a refusal does not ask again", async () => {
    const { rerender, props } = mount({ issues: idle });
    await settle();
    act(() => wantPush());
    await settle();
    expect(plugin.registerForPushNotifications).toHaveBeenCalledTimes(1);
    expect(pushState()).toEqual({ kind: "refused" });
    rerender({ ...props, issues: running });
    await settle();
    expect(plugin.registerForPushNotifications).toHaveBeenCalledTimes(1);
  });
});

describe("usePush: a tapped notification", () => {
  it("listens from the start and routes a tap only once the list is loaded", async () => {
    const { rerender, props } = mount({ workspaceId: null, issues: [] });
    await settle();
    expect(plugin.onNotificationClicked).toHaveBeenCalledTimes(1);
    act(() => tapListener!({ id: 1, data: { kind: "done", item: "t2" } }));
    await settle();
    expect(props.onOpen).not.toHaveBeenCalled();
    rerender({ ...props, workspaceId: "w1", issues: running });
    await settle();
    expect(props.onOpen).toHaveBeenCalledTimes(1);
    expect(props.onOpen).toHaveBeenCalledWith({ view: "issue", id: "t2" });
    rerender({ ...props, workspaceId: "w1", issues: [...running] });
    await settle();
    expect(props.onOpen).toHaveBeenCalledTimes(1);
  });

  it("opens the Inbox for a Done task the server no longer has", async () => {
    const { props } = mount({ issues: running });
    await settle();
    act(() => tapListener!({ id: 1, data: { kind: "done", item: "t9" } }));
    await settle();
    expect(lookup.loadIssueStatus).toHaveBeenCalledWith("t9");
    expect(props.onOpen).toHaveBeenCalledWith({ view: "inbox", openId: null });
  });

  it("opens the Inbox on the item, which stays to open until it is used", async () => {
    const { result, props } = mount({ issues: running });
    await settle();
    act(() => tapListener!({ id: 1, data: { kind: "question", item: "t1" } }));
    await settle();
    expect(props.onOpen).toHaveBeenCalledWith({ view: "inbox", openId: "t1" });
    expect(result.current.openId).toBe("t1");
    act(() => result.current.opened());
    expect(result.current.openId).toBeNull();
  });

  it("ignores a tap without a kind and an item", async () => {
    const { props } = mount({ issues: running });
    await settle();
    act(() => tapListener!({ id: 1, data: {} }));
    await settle();
    expect(props.onOpen).not.toHaveBeenCalled();
  });
});
