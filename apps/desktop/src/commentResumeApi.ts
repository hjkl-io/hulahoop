import { addComment, gql } from "./api";

/**
 * Sends a comment; with `resume`, the task resumes as Resume would right after it is stored.
 * With `post` and no `resume`, it is posted to the task's GitHub issue as well.
 * Returns why the resume could not start (the comment is kept then), or null.
 */
export async function sendComment(issueId: string, body: string, resume: boolean, post = false): Promise<string | null> {
  if (!resume) {
    await (post ? addComment(issueId, body, true) : addComment(issueId, body));
    return null;
  }
  const data = await gql<{ commentAndResume: { comment: { id: string }; resumed: boolean; note: string | null } }>(
    `mutation ($id: UUID!, $body: String!) { commentAndResume(issueId: $id, body: $body) { comment { id } resumed note } }`,
    { id: issueId, body },
  );
  return data.commentAndResume?.note ?? null;
}
