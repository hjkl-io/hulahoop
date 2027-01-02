import { useState } from "react";
import type { Issue } from "../api";
import { sendComment } from "../commentResumeApi";
import ComposerFoot from "./ComposerFoot";
import type { MentionCandidate } from "./MentionEditor";
import { MentionEditor } from "./prose";

/** The task's comment box: the text, the offer to post it to GitHub too, and the buttons that send it. */
export default function Composer({ issue, candidates, asked, draft, onDraft, onChanged, onError }: {
  issue: Issue;
  candidates: MentionCandidate[];
  /** The task waits on an agent's question, which only an answer resumes. */
  asked: boolean;
  /** The unsent comment; the task screen keeps it per task. */
  draft: string;
  onDraft: (update: (current: string) => string) => void;
  onChanged: () => void | Promise<void>;
  onError: (message: string) => void;
}) {
  const [sending, setSending] = useState(false);
  const [post, setPost] = useState(false);
  const canPost = !!issue.canPostToHub;
  // A reload can withdraw the offer while the box is ticked.
  const posting = post && canPost;

  async function send(resume = false) {
    const sent = draft;
    const body = sent.trim();
    if (!body || sending) return;
    setSending(true);
    try {
      const note = await sendComment(issue.id, body, resume, posting && !resume);
      setPost(false);
      // Only clear what was sent: text typed while the comment was on its way stays.
      onDraft((current) => (current === sent ? "" : current));
      await onChanged();
      if (note) onError(note);
    } catch (cause) {
      onError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setSending(false);
    }
  }

  return (
    <div className="composer">
      <MentionEditor value={draft} onChange={(value) => onDraft(() => value)} candidates={candidates} onSubmit={() => void send()} />
      <ComposerFoot
        blocked={issue.status === "blocked"}
        asked={asked}
        resumeOffered={!!issue.resumeOffered}
        disabled={sending || !draft.trim()}
        canPost={canPost}
        post={posting}
        onPost={setPost}
        onSend={(resume) => void send(resume)}
      />
    </div>
  );
}
