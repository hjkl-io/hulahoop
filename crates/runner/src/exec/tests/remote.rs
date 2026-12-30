use super::github_remote;

#[test]
fn a_github_remote_names_its_owner_and_repository() {
    for remote in [
        "git@github.com:hjkl-io/hulahoop.git",
        "https://github.com/hjkl-io/hulahoop",
        "https://github.com/hjkl-io/hulahoop.git",
        "ssh://git@github.com/hjkl-io/hulahoop.git",
    ] {
        let (owner, name) = github_remote(remote).expect(remote);
        assert_eq!(owner, "hjkl-io", "{remote}");
        assert_eq!(name, "hulahoop", "{remote}");
    }
}

#[test]
fn a_remote_somewhere_else_is_refused_by_name() {
    let error =
        github_remote("https://gitlab.com/hjkl-io/hulahoop.git").expect_err("gitlab is not github");
    assert!(
        error.to_string().contains("somewhere else"),
        "unhelpful: {error}"
    );
}
