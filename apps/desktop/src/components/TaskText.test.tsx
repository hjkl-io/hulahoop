import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { DescriptionField, TitleField } from "./TaskText";

const ON_GITHUB = "Edit this on GitHub";
const titleBox = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Title" });

describe("TitleField", () => {
  it("cannot be edited when read-only, and says where to edit it", () => {
    const onSave = vi.fn();
    render(<TitleField title="A task" onSave={onSave} readOnly />);
    expect(titleBox().readOnly).toBe(true);
    expect(titleBox().title).toBe(ON_GITHUB);
    fireEvent.change(titleBox(), { target: { value: "Another" } });
    fireEvent.blur(titleBox());
    expect(onSave).not.toHaveBeenCalled();
  });

  it("saves an edit otherwise", () => {
    const onSave = vi.fn();
    render(<TitleField title="A task" onSave={onSave} />);
    expect(titleBox().readOnly).toBe(false);
    expect(titleBox().title).not.toBe(ON_GITHUB);
    fireEvent.change(titleBox(), { target: { value: "Another" } });
    fireEvent.blur(titleBox());
    expect(onSave).toHaveBeenCalledWith("Another");
  });
});

describe("DescriptionField", () => {
  const field = (over: { body?: string; draft?: string; readOnly?: boolean } = {}) => {
    const onDraft = vi.fn();
    render(<DescriptionField body="The body." draft={undefined} onDraft={onDraft} onSave={vi.fn(async () => true)} {...over} />);
    return onDraft;
  };

  it("offers no edit when read-only, and says where to edit it", () => {
    const onDraft = field({ readOnly: true });
    const edit = screen.getByRole<HTMLButtonElement>("button", { name: "Edit" });
    expect(edit.disabled).toBe(true);
    expect(edit.title).toBe(ON_GITHUB);
    fireEvent.click(edit);
    expect(onDraft).not.toHaveBeenCalled();
  });

  it("shows the text, not the editor, when a draft was left from before", () => {
    field({ readOnly: true, draft: "Half an edit" });
    expect(screen.getByText("The body.")).toBeTruthy();
    expect(screen.queryByText("Half an edit")).toBeNull();
    expect(screen.queryByRole("textbox")).toBeNull();
    expect(screen.queryByRole("button", { name: "Done" })).toBeNull();
  });

  it("does not tell the reader to choose Edit when there is no text and no edit", () => {
    field({ readOnly: true, body: "" });
    expect(screen.getByText("No description. Add one on GitHub.")).toBeTruthy();
    expect(screen.queryByText(/Choose Edit/)).toBeNull();
  });

  it("opens the editor otherwise", () => {
    const onDraft = field();
    const edit = screen.getByRole<HTMLButtonElement>("button", { name: "Edit" });
    expect(edit.disabled).toBe(false);
    fireEvent.click(edit);
    expect(onDraft).toHaveBeenCalledTimes(1);
    expect(onDraft.mock.calls[0][0](undefined)).toBe("The body.");
  });
});
