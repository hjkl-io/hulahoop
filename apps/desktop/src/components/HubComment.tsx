import type { ReactNode } from "react";
import type { Comment } from "../api";
import Icon from "../Icon";
import { Avatar, fmtWhen } from "./TaskBits";
import "./HubComment.css";

/** The GitHub icon beside a comment's author, with `label` saying what it means there. */
export function HubMark({ label }: { label: string }) {
  return (
    <span className="hub-mark" role="img" aria-label={label} title={label}>
      <Icon name="github" size={12} />
    </span>
  );
}

/** A comment written on the task's GitHub issue: its writer's login beside the GitHub icon, and the text as children. */
export default function HubComment({ comment, children }: { comment: Comment; children: ReactNode }) {
  return (
    <li className="act" id={`comment-${comment.id}`}>
      <Avatar name={comment.author} kind="human" />
      <div className="act-main">
        <div className="act-head">
          <strong>@{comment.author}</strong>
          <HubMark label="From GitHub" />
          <time className="dim">{fmtWhen(comment.createdAt)}</time>
        </div>
        {children}
      </div>
    </li>
  );
}
