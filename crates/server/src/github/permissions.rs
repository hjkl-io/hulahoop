//! The permissions Hulahoop needs from the App, checked against what an
//! installation grants and against a job's error text.

/// One permission Hulahoop needs from the app, and why.
#[derive(Debug)]
pub struct Needed {
    /// GitHub's key in an installation's `permissions`.
    pub key: &'static str,
    /// As GitHub's settings page names it.
    pub name: &'static str,
    /// `read` or `write`.
    pub level: &'static str,
    /// The feature it serves, one short phrase.
    pub serves: &'static str,
}

const fn needed(
    key: &'static str,
    name: &'static str,
    level: &'static str,
    serves: &'static str,
) -> Needed {
    Needed {
        key,
        name,
        level,
        serves,
    }
}

/// Everything Hulahoop needs from the app. The agent token asks for the read
/// permissions at the bottom, and GitHub refuses the whole token without them.
pub const NEEDED: [Needed; 8] = [
    needed(
        "contents",
        "Contents",
        "write",
        "Pushing a task's branch and landing a merge",
    ),
    needed(
        "pull_requests",
        "Pull requests",
        "write",
        "Opening and updating pull requests, and posting the reviewer's verdict",
    ),
    needed(
        "workflows",
        "Workflows",
        "write",
        "Pushing a branch that changes a file under .github/workflows",
    ),
    needed(
        "checks",
        "Checks",
        "read",
        "Watching a pull request's checks",
    ),
    needed(
        "security_events",
        "Code scanning alerts",
        "read",
        "Agents reading code scanning alerts",
    ),
    needed(
        "statuses",
        "Commit statuses",
        "read",
        "Agents reading commit statuses",
    ),
    needed(
        "issues",
        "Issues",
        "read",
        "Bringing a repository's issues in as tasks, and agents reading issues and pull request comments",
    ),
    needed(
        "actions",
        "Actions",
        "read",
        "Agents reading workflow runs and their logs",
    ),
];

/// One needed permission against what an installation grants.
#[derive(Debug, Clone, serde::Serialize, async_graphql::SimpleObject)]
pub struct GithubPermission {
    pub key: String,
    pub name: String,
    pub needed: String,
    pub granted: Option<String>,
    pub ok: bool,
    pub serves: String,
}

/// How much a permission level allows: none < read < write < admin.
pub(crate) fn level_rank(level: &str) -> u8 {
    match level {
        "read" => 1,
        "write" => 2,
        "admin" => 3,
        _ => 0,
    }
}

/// One installation's grants against [`NEEDED`], in table order.
pub fn check_permissions(granted: &serde_json::Value) -> Vec<GithubPermission> {
    NEEDED
        .iter()
        .map(|need| {
            let level = granted[need.key].as_str().map(str::to_string);
            let ok = level_rank(level.as_deref().unwrap_or("")) >= level_rank(need.level);
            GithubPermission {
                key: need.key.to_string(),
                name: need.name.to_string(),
                needed: need.level.to_string(),
                granted: level,
                ok,
                serves: need.serves.to_string(),
            }
        })
        .collect()
}

fn needed_by_key(key: &str) -> Option<&'static Needed> {
    NEEDED.iter().find(|n| n.key == key)
}

/// The word between the last two backticks before `` ` permission``, as in
/// GitHub's ``without `workflows` permission``.
fn backticked_permission(error: &str) -> Option<&str> {
    let end = error.find("` permission")?;
    let start = error[..end].rfind('`')? + 1;
    Some(&error[start..end])
}

/// The needed permission a job's error text says is missing, if any.
pub fn missing_permission(error: &str) -> Option<&'static Needed> {
    if let Some(word) = backticked_permission(error) {
        return needed_by_key(word);
    }
    if error.contains("Resource not accessible by integration") {
        const PULL_REQUESTS: [&str; 3] = [
            "github refused the pull request",
            "github refused the review",
            "github refused the verdict comment",
        ];
        if PULL_REQUESTS.iter().any(|prefix| error.contains(prefix)) {
            return needed_by_key("pull_requests");
        }
        if error.contains("github refused the check runs") {
            return needed_by_key("checks");
        }
    }
    if error.contains("Permission to ") && error.contains(" denied to ") {
        return needed_by_key("contents");
    }
    None
}
