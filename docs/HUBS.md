# Code hubs

What a new code hub implements, what it may leave out, and what in Hulahoop
still says GitHub.

## What a hub is

A code hub is the service that holds a repository, its pull requests, their
reviews, checks and comments. The server reaches one through three traits in
`crates/server/src/hub.rs`: `HubKind` is the kind of hub, `HubLogin` is
Hulahoop's own identity there, and `Hub` is the hub as one token sees it. Three
more, `ReviewerRequests`, `CheckDetails` and `HubIssues`, are for hubs that can
do what they say. GitHub is the only hub today:
`crates/server/src/github/hub.rs` implements `Hub` and all three optional
traits, `crates/server/src/github/kind.rs` the other two.

`Hubs` in `crates/server/src/hub/registry.rs` holds every kind the server
knows, by `HubKind::name`. That name is what a row holds: `repos.hub` says
which hub a repository is on, and `personal_tokens.provider` which hub a
person's token is for. The server asks a repository's own hub, never a fixed
one.

## The operations

| Operation | Served by | Optional |
| --- | --- | --- |
| Connect and list repositories | `HubKind::login`, `HubKind::client`, `HubKind::split_remote`, `HubLogin::repositories`, `Hub::account`, `Hub::repo_info`, `Hub::has_commits`, `Hub::can_list_pulls` | no |
| Scoped credential | `HubLogin::token` with a `TokenUse` (`Clone`, `Repository`, `Agent`), no wider than the use needs; `HubLogin::job_grant`, what a runner job is given to act as the login | no |
| Open a pull request, push | The runner's `open_pr` job. The server puts the hub's name (`hub`) and the login's grant (`pull_request.app_token`) in the job's spec. The runner's side is `HostHub` in `crates/runner/src/exec/hub.rs`, chosen from the spec's `hub` by `host_hub` and implemented for GitHub in `crates/runner/src/exec/github/hub.rs` | no |
| Read | `Hub::recent_pulls`, `open_pulls`, `pull`, `files`, `reviews`, `line_comments`, `unresolved_comments`, `behind_by`, `branch_exists`; `HubLogin::bot_login` tells which pull requests are Hulahoop's own | `bot_login` may answer `None` |
| Review | `Hub::review`, a verdict and its line comments together | no |
| Request reviewers | `ReviewerRequests::request_reviewers`, offered through `Hub::reviewer_requests` | yes |
| Checks | `Hub::checks`; `Hub::failed_ci_runs`, `ci_run` and `rerun_failed` to run failed ones again | no |
| Notes a check left on lines | `CheckDetails::check_notes`, offered through `Hub::check_details` | yes |
| Issues and their comments | `HubIssues::issues_since`, `issue_comments_since`, offered through `Hub::issues`. Both answer what changed at or after a moment, least recently changed first; a pull request is never answered as an issue | yes |
| Write issues and milestones | `HubIssues::create_issue`, `change_issue`, `milestones`, `create_milestone`, `rename_milestone`; `HubLogin::may_write_issues` says beforehand whether the login may. `IssueChange::close` closes the issue with a reason, `CloseAs`. `issue_sync/close.rs` closes with `change_issue`; `issue_sync/publish.rs` calls `create_issue` and `change_issue`; `issue_sync/milestones.rs` calls `change_issue` and the milestone methods | yes |
| Comment on an issue | `HubIssues::comment_on_issue`, as the login the hub is reached with. `issue_sync/answer.rs` calls it | yes |
| Merge | `Hub::merge`, `update_branch`, `delete_branch` | no |
| Learn about changes | No hub method. The server polls: `pull_sync_loop` in `crates/server/src/pulls/sync.rs` reads every linked repository each `SYNC_INTERVAL`, and `issue_sync_loop` in `crates/server/src/issue_sync/poll.rs` reads the issues and comments of every repository set to Inbound or Two-way, every 120 seconds, when the setting changes to either and when a task with an issue is moved to Done or Cancelled, with Hulahoop's own login. In both modes the same round then closes the issues of finished tasks, and on Two-way publishes tasks | |

Three calls carry a rule the server relies on. `merge` and `update_branch` must
refuse when the branch is no longer at the `head` they are given, and
`delete_branch` counts a branch that is already gone as deleted.

Two calls on milestones carry one too: `create_milestone` and `rename_milestone`
must refuse a title another milestone holds.

## Closing

On Inbound and on Two-way, a round of the issue poll closes the issues of
finished tasks (`crates/server/src/issue_sync/close.rs`), after its issues and
comments were read without a failure and before anything is published:

- A Cancelled task's issue is closed as not planned. The issue of a task that is
  Done, or whose pull request was merged, is closed as completed. Why a task was
  abandoned stays in Hulahoop.
- An issue is closed once per finish; `hub_issues.close_sent_at` holds when. One
  that is closed already is left as it is, and one that somebody opens again on
  the hub stays open. A task that is reopened does not reopen its issue, and
  its next finish closes the issue again.
- Every round first asks `HubLogin::may_write_issues`. When the login may not,
  nothing is closed or published and the repository shows why, in both modes.
- An issue the hub refuses to close, also one deleted there, does not stop the
  next one or the publishing, and is tried again each round. A rate limit, a 401
  or 403, and a hub that cannot be reached end the round.

The description of a task's pull request ends with `Fixes #<number>`, or
`Fixes <owner>/<name>#<number>` for an issue of another repository
(`crates/server/src/pulls/description.rs`), so a merge into the default branch
closes the issue at once. The line is not added twice. An open pull request gets
it at the task's next handover to In review.

## Answering a reporter

A person can post a comment from a task to the task's issue, so that whoever
filed it reads the answer (`crates/server/src/issue_sync/answer.rs`): `addComment`
with `postToHub: true`, or the person tool `post_comment`. Lumi posts only when a
person asks for it in the conversation. Every other comment, and everything an
agent or the server writes, stays in Hulahoop.

- It is posted while the person waits, not by a round of the poll, and by
  Hulahoop's own login, not the person's.
- The hub is written first, and the comment is stored on the task only when the
  hub took it. Nothing is written on either side when the comment is blank, when
  the task has no issue, when the sync of the issue's repository is off, when the
  hub is not reached, when `HubLogin::may_write_issues` answers no, or when the
  hub refuses the comment. The repository is the one the issue is in, whatever
  repository the task has now. A closed issue and a finished task can still be
  answered.
- The stored comment is tied to the hub's (`hub_issue_comments`, created by
  `hulahoop`), so no round brings it back. The post holds the poll's lock until
  the tie is stored, and so may wait for a round under way.
- When the hub took the comment and it could not be stored here, the person is
  told so, and the next round brings it in as a comment from the hub.
- The hub gets the text, cut at 60 000 characters, and the line
  `— <name>, via Hulahoop`; the name is `Lumi` for Lumi's. The task keeps the
  text as written. An `@name` goes out as written.

## Tasks published as issues

Nobody can choose Two-way yet. On a repository stored as Two-way, a round of the
issue poll ends by writing what the hub lacks
(`crates/server/src/issue_sync/publish.rs` and `milestones.rs`), once its issues and comments were
read without a failure:

- An unfinished, unmerged task that is in a milestone and has no issue becomes
  one, at most 30 in a round, oldest first. An edit of its title or description
  is sent in the next round, whatever the task's status.
- The issue's text is the description, cut at 60 000 characters, and a footer
  with the task's key and the marker `<!-- hulahoop-task: <task id> -->`.
- Nothing written on the issue comes back into the task's text. An edit there
  stays until the task's text changes. Comments still come in, and closing or
  reopening the issue is noted on the task.
- An issue by Hulahoop's own login is never filed as a task, in any mode. When
  its marker names a task of the repository that has no issue, as after a crash
  between writing the issue and storing its link, the two are linked. This needs
  `HubLogin::bot_login`; without one such an issue comes in as a new task.
- The task's milestone is the hub milestone with exactly its name in that
  repository, open or closed, or a new one. Only the name is sent: no
  description, date or state. Renaming the milestone renames it on the hub; a
  name the hub refuses is tried again each round.
- A new issue is filed in its milestone. Giving a linked task another milestone,
  or none, moves the issue or takes it out and changes nothing else, also for an
  issue that came in from the hub. A task whose milestone could not be found or
  made waits for a later round.
- A milestone changed on the hub, or an issue moved there, is neither read nor
  put back.
- Two milestones of one name cannot both be on the hub. The tasks of the second
  wait, and the repository shows the problem, until one is renamed.
- A hub that refuses one issue does not stop the next. A rate limit, a 401, 403
  or 404, and a hub that cannot be reached end the pass.

## The words a hub maps its own onto

The server's vocabulary is fixed text. A hub with other words translates them
when it reads an answer. The shapes are in `crates/server/src/hub/types.rs`,
those of issues in `crates/server/src/hub/issues.rs`.

| What | Words |
| --- | --- |
| A review's `state` | `APPROVED`, `CHANGES_REQUESTED`, `COMMENTED`, `DISMISSED`, `PENDING` |
| A pull request's `state` | `open` or `closed`. A merged one is `closed` with `merged` set |
| An issue's `state` | `open` or `closed` |
| A check's `status` | `queued`, `in_progress`, `completed` |
| A check's `conclusion` | `success`, `neutral` and `skipped` are not failing. Anything else on a `completed` check is, such as `failure` |
| A file's `status` | `added`, `removed`, `modified`, `renamed` |
| The side of a diff | `LEFT` for the old text, `RIGHT` for the new |
| A line comment's or an issue comment's `id` | The hub's name, a hyphen and the hub's own id, such as `github-7` |
| A time | RFC 3339 text |

A refusal is a `HubError` (`crates/server/src/hub/error.rs`). Its message reads
`<Hub> refused <call> (<status>): <reason>`; `HubError::said` takes the reason
from what follows the status. Callers act on the rest of it:

- `status` 404 or 410: the thing is gone.
- `status` 401, 403 or 404 without a rate limit: this token may not see it, and
  a read is tried again as Hulahoop's own login.
- `status` `None`: the hub could not be reached.
- `rate_limited_until`: the server stops asking until that moment.

## Optional capabilities

A hub offers one by answering `Some` from `reviewer_requests()`,
`check_details()` or `issues()`. All three answer `None` unless the hub says
otherwise.

- **Without `ReviewerRequests`**, nobody is asked to review again after a rework
  lands on their pull request. The rework itself goes through.
- **Without `CheckDetails`**, a failing check reaches the agent with its name,
  conclusion, title and summary, and no notes on lines.
- **Without `HubIssues`**, a repository's issues are not synced. One set to
  Inbound or Two-way shows "The hub that holds … has no issues to read."
  (`issue_sync/poll.rs`).

`crates/server/src/hub/tests/open_to_merge.rs` takes a task from its first
published head to its merge on `MemoryHub`, a hub that cannot ask
for reviewers and keeps no check notes, and asserts that GitHub is asked nothing
on the way.

## Not behind the interface yet

- **Setting up GitHub's connection**: the App's id and key, its slug, its
  installations and their permissions. It is in `engine/connectors/`,
  `engine/notes.rs`, `tenancy.rs` and `gql/query/setup.rs`.
- **Publishing a release**: `release_drafts/` uses GitHub's own client.
- **Storing a person's token**: `setGithubToken` checks and stores one for
  GitHub only. Reading a token already goes by the repository's hub.
- **Listing repositories to link**: `githubRepos` and `githubRepoEmpty` ask
  GitHub, not a hub the caller names. GitHub's `HubLogin::repositories` also
  reads the API's address from the environment, not from the engine.
- **A repository's `owner/name`**: `Repo::full_name` reads `Hubs::default()`, so
  a hub has to be registered there for its repositories to have one.

Paths are under `crates/server/src`. The files allowed to name `crate::github`
are the list in `hub/tests/boundary.rs`; a test fails when another one does.

## Names that say GitHub where they mean the hub

None of these is renamed: the released app asks for the GraphQL names, and
runners and stored rows hold the others. The lists come from searching
`crates/server/src` (without `github/`) and `apps/desktop/src` for `github`, in
any case, tests left out. Names marked **GitHub's own** mean GitHub itself and
stay right when a second hub arrives.

### GraphQL

| Name | Means |
| --- | --- |
| `githubAccount`, type `GithubAccount` | the person's account on the hub |
| `setGithubToken`, `clearGithubToken` | the person's token for the hub |
| `githubRepos`, type `GithubRepo` | the repositories Hulahoop's login reaches (the Rust method is `github_repositories`) |
| `githubRepoEmpty` | whether a repository on the hub has no commits |
| `githubInstallations`, types `GithubInstallation` and `GithubPermission` | GitHub's own |
| `createGithubApp`, `disconnectGithubApp` | GitHub's own |
| `githubUrl` on a release | GitHub's own, until releases are behind the interface |

### Specs, stored rows and the environment

| Name | Where | Means |
| --- | --- | --- |
| `github_token` | the run's spec, `api/spec.rs` | the token an agent reads the hub with; the runner sets it as `GITHUB_TOKEN` and `GH_TOKEN` |
| `app_token` | a job's spec, `api/job_spec.rs` | the grant of Hulahoop's login. It says App, which is GitHub's word |
| `github-<n>` | a line comment's or an issue comment's id, `github/read/comments.rs` and `github/read/issues.rs` | GitHub's own; another hub uses its own name |
| `github` | `repos.hub`, `personal_tokens.provider`, the connection's id | GitHub's own |
| `github_app` | the connection's kind | GitHub's own |
| `github_release_id`, `github_url` | columns of a release; `github_url` is also in the MCP release tools' answer | GitHub's own |
| `HULAHOOP_GITHUB_API` | the environment | GitHub's own |

### Rust names in the server

These mean the hub:

| Name | Declared in |
| --- | --- |
| `GithubCache` | `pulls/cache.rs` |
| `github_cache` | `engine.rs` |
| `GithubAccount`, `as_github` (on two types) | `pulls/types.rs` |
| `github_account`, `set_github_token`, `clear_github_token` | `pulls/account.rs`; resolvers in `gql/query/pull_requests.rs` and `gql/mutation/pull_requests.rs` |
| `on_github` | `pulls/branch_choice.rs` |
| `record_github_merge` | `finish.rs` |
| `failed_github_job_comment` | `engine/notes.rs` |
| `agent_github_token` | `engine/connectors/github.rs` |
| `github_repositories` | `tenancy.rs` |
| `github_repos` | `gql/query/setup.rs` |
| `github_repo_empty` | `gql/repository.rs`; resolver in `gql/query/setup.rs` |
| `github_full_name` | `gql/repository.rs`; served as `fullName` |

These are GitHub's own:

| Name | Declared in |
| --- | --- |
| `github_api` | `engine.rs` |
| `GITHUB`, `KIND_GITHUB_APP` | `connectors.rs` |
| `github_token` (the App's signed token) | `engine/connectors/github.rs` |
| `set_github_app` | `engine/connectors/setting.rs` |
| `create_github_app`, `disconnect_github_app` | `gql/mutation/connections.rs` |
| `github_installations` | `tenancy.rs`; resolver in `gql/query/setup.rs` |
| `GithubInstallation`, `GithubKind`, `Github` | `github/`, used from `tenancy.rs`, `hub/registry.rs` and `release_drafts/` |
| `read_github` | `release_drafts/access.rs` |
| `github_release_id`, `github_url`, `github_id` | `services/release_drafts.rs` |
| `release_with_github` | `mcp/release_tools.rs` |
| `github_pat_`, a token's prefix | `pulls/reading.rs` |

### Names in the app

| Name | Declared in | Means |
| --- | --- | --- |
| `GithubAccount`, `GITHUB_ACCOUNT_FIELDS`, `loadGithubAccount`, `setGithubToken`, `clearGithubToken` | `api/pullRequests.ts` | the hub |
| `GithubRepo`, `loadGithubRepos` | `api/workspace.ts` | the hub |
| `githubRepoEmpty` | `repoState.ts` | the hub |
| `GithubAccountBlock` | `screens/Settings.tsx` | the hub |
| `linkGithub` | `components/ProjectDialog.tsx` | the hub |
| `filesFromGithub` | `components/diff.ts` | the hub |
| `GithubInstallation`, `GithubPermission`, `loadGithubInstallations` | `api/workspace.ts` | GitHub's own |
| `GithubPermissions` | `components/GithubPermissions.tsx` | GitHub's own |
| `githubUrl` | `releaseApi.ts` | GitHub's own |

### Sentences a person reads

The server says GitHub in these on any hub:

| Sentence | File |
| --- | --- |
| `NO_TOKEN_REASON`: "Add your GitHub token in Settings → Personal" | `pulls.rs` |
| `OWN_PULL_REASON`: "GitHub does not let you review your own pull request" | `pulls.rs` |
| "no linked GitHub repository has id …" | `pulls/branch.rs`, `pulls/merge.rs`, `pulls/review.rs`, `pulls/upkeep.rs` |
| "GitHub names no branch for …" | `pulls/branch.rs` |
| "… is already a branch on GitHub; name another" | `pulls/branch_choice.rs` |
| "the task's repository has no GitHub remote to ask" | `pulls/merge_state.rs` |
| "Your GitHub token may not re-run checks in …", "GitHub refused to re-run the checks on …", "GitHub refused to update …", "The failing checks on … were not run by GitHub Actions …" | `pulls/upkeep.rs` |
| "GitHub's rate limit was reached; syncing again after …" | `pulls/cache.rs` |
| "GitHub did not accept this token. …", "GitHub accepted the token but named no account", "no GitHub access for …" | `pulls/account.rs` |
| "Merged as … on github. …" | `finish.rs` |
| "GitHub could not be asked about pull request …", "github reports … merged but names no revision", "Pull request … is still open on GitHub. …" | `finish.rs` |
| "no GitHub app is connected" | `gql/repository.rs` |
| "GitHub is not connected. Connect it in Connectors." | `issue_sync/setting.rs` |
| "GitHub is not connected, or its App cannot reach …", "Hulahoop's GitHub App may not read issues in …. Grant it the Issues permission.", "Hulahoop's GitHub App may not write issues in …: closing an issue and posting a comment will not work, and on Two-way nothing is published. Grant it Issues: Read and write." | `issue_sync/poll.rs` |
| "`…` has no GitHub issue, so there is nowhere to post this.", "The comment was not posted to GitHub, and was not stored here: …", "The comment is on GitHub, but could not be stored here" | `issue_sync/answer.rs` |
| "…'s issue #… was not closed: …" | `issue_sync/close.rs` |
| "… was not published: …", "…'s issue #… was not updated: …" | `issue_sync/publish.rs` |
| "Issue #… was closed on GitHub.", "Issue #… was reopened on GitHub." | `issue_sync/import.rs` |
| "…'s title and description come from GitHub issue #…. Edit them there." | `issue_sync/owned_text.rs` |
| "no usable GitHub app is stored. …" | `tenancy.rs` |
| The descriptions of the project list and the pull request tools | `mcp/tools.rs`, `mcp/pull_action_tools.rs` |

The app says it in these places:

| What it words | File |
| --- | --- |
| The token hint, the empty states, the subtitle and the sync's messages | `screens/PullRequests.tsx` |
| The account block | `screens/Settings.tsx` |
| `NO_TOKEN`, a pull request that is gone, "Open on GitHub", deleting a branch | `components/PullRequestPane.tsx` |
| The conflict check that has no answer | `components/PullRequestChips.tsx` |
| The state of a pending line comment | `components/DiffView.tsx` |
| Searching for a repository, and where its description comes from | `components/ProjectDialog.tsx` |
| The line under "Sync issues", and the title of a project card's sync icon | `components/RepoIssueSync.tsx`, `screens/Misc.tsx` |

Sentences about the App, its permissions and releases mean GitHub itself. They
are in `connectors.rs`, `engine/notes.rs`, `engine/connectors/setting.rs`,
`release_drafts/` and `mcp/release_tools.rs` in the server, and in
`components/ConnectDialog.tsx`, `components/GithubPermissions.tsx`,
`components/MilestoneReleases.tsx`, `components/NewMilestoneDialog.tsx`,
`components/ReleasePublish.tsx`, `components/ReleaseSheet.tsx`,
`components/ReleasesSection.tsx` and `useReleaseSheet.ts` in the app.
