import type { ReactNode } from "react";
import type { Comment } from "../api";
import Icon from "../Icon";
import { Avatar, fmtWhen } from "./TaskBits";
import "./HubComment.css";

/** A comment written on the task's GitHub issue: its writer's login beside the GitHub icon, and the text as children. */
export default function HubComment({ comment, children }: { comment: Comment; children: ReactNode }) {
  return (
    <li className="act" id={`comment-${comment.id}`}>
      <Avatar name={comment.author} kind="human" />
      <div className="act-main">
        <div className="act-head">
          <strong>@{comment.author}</strong>
          <span className="hub-mark" role="img" aria-label="From GitHub" title="From GitHub">
            <Icon name="github" size={12} />
          </span>
          <time className="dim">{fmtWhen(comment.createdAt)}</time>
        </div>
        {children}
      </div>
    </li>
  );
}
