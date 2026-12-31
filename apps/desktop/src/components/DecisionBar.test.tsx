import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { DecisionSetup } from "../api";

const api = vi.hoisted(() => ({ setDecisionBar: vi.fn() }));

vi.mock("../api", () => api);

import { DecisionBar } from "./DecisionBar";

const REFUSAL = "how sure the decision model must be is a number from 0.50 to 0.99; 1.2 is outside it";

const setup = (bar: number): DecisionSetup => ({ source: "openrouter", active: true, sources: [], bar, barMin: 0.5, barMax: 0.99 });

const onSaved = vi.fn();
const onError = vi.fn();

const shown = (bar = 0.8) => {
  render(<DecisionBar bar={bar} min={0.5} max={0.99} onSaved={onSaved} onError={onError} />);
  return screen.getByLabelText(/Act on a reading when it is at least/) as HTMLInputElement;
};

beforeEach(() => {
  api.setDecisionBar.mockReset();
  onSaved.mockReset();
  onError.mockReset();
});

describe("DecisionBar", () => {
  it("shows the bar with two decimals, its range, and what happens below it", () => {
    const field = shown(0.8);
    expect(field.value).toBe("0.80");
    expect([field.type, field.min, field.max, field.step]).toEqual(["number", "0.5", "0.99", "0.01"]);
    expect(screen.getByText("Below this, Hulahoop goes on as if no decision model were connected.")).toBeTruthy();
  });

  it("saves when the field is left", async () => {
    api.setDecisionBar.mockResolvedValue(setup(0.9));
    const field = shown();
    await userEvent.clear(field);
    await userEvent.type(field, "0.9");
    expect(api.setDecisionBar).not.toHaveBeenCalled();
    fireEvent.blur(field);
    expect(api.setDecisionBar).toHaveBeenCalledExactlyOnceWith(0.9);
    await waitFor(() => expect(onSaved).toHaveBeenCalledWith(setup(0.9)));
  });

  it("saves once on Enter, and is disabled while it saves", async () => {
    let answer: (saved: DecisionSetup) => void = () => {};
    api.setDecisionBar.mockImplementation(() => new Promise((resolve) => (answer = resolve)));
    const field = shown();
    await userEvent.clear(field);
    await userEvent.type(field, "0.65{Enter}");
    expect(api.setDecisionBar).toHaveBeenCalledExactlyOnceWith(0.65);
    expect(field.disabled).toBe(true);
    answer(setup(0.65));
    await waitFor(() => expect(field.disabled).toBe(false));
    expect(onSaved).toHaveBeenCalledExactlyOnceWith(setup(0.65));
  });

  it("asks nothing when the value is the same", async () => {
    const field = shown();
    await userEvent.clear(field);
    await userEvent.type(field, "0.8{Enter}");
    fireEvent.blur(field);
    expect(api.setDecisionBar).not.toHaveBeenCalled();
  });

  it("leaves the range to the server: its refusal is passed on and the stored value comes back", async () => {
    api.setDecisionBar.mockRejectedValue(new Error(REFUSAL));
    const field = shown();
    await userEvent.clear(field);
    await userEvent.type(field, "1.2{Enter}");
    expect(api.setDecisionBar).toHaveBeenCalledWith(1.2);
    await waitFor(() => expect(onError).toHaveBeenCalledWith(REFUSAL));
    await waitFor(() => expect(field.value).toBe("0.80"));
    expect(onSaved).not.toHaveBeenCalled();
  });
});
