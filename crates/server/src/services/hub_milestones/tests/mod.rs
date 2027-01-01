use super::*;
use crate::services::testing::TestDb;
use crate::services::tests::rows::repository;
use crate::services::MilestoneService;

async fn milestone(db: &Db, workspace: Uuid, title: &str) -> Uuid {
    MilestoneService::new(db)
        .create(workspace, None, title.into(), String::new(), None)
        .await
        .unwrap()
        .id
}

/// The milestone as number `number` of `repo`, sent as `Beta`.
fn sent(milestone_id: Uuid, repo_id: Uuid, number: i64) -> NewHubMilestone<'static> {
    NewHubMilestone {
        milestone_id,
        repo_id,
        number,
        url: "https://github.com/acme/widgets/milestone/3",
        title: "Beta",
    }
}

/// The repository's rows as number and the name last sent.
async fn held(db: &Db, repo: Uuid) -> Vec<(i64, String)> {
    let rows = HubMilestoneService::new(db).in_repo(repo).await.unwrap();
    rows.into_iter()
        .map(|(link, _)| (link.number, link.title))
        .collect()
}

#[tokio::test]
async fn a_repositorys_milestones_are_read_by_number_with_their_names_now() {
    let (db, workspace) = TestDb::new("hub-milestones-read").await;
    let repo = repository(&db, workspace).await;
    let other_repo = repository(&db, workspace).await;
    let beta = milestone(&db, workspace, "Beta").await;
    let gamma = milestone(&db, workspace, "Gamma").await;
    let service = HubMilestoneService::new(&db);
    service.link(sent(gamma, repo, 4)).await.unwrap();
    service.link(sent(beta, repo, 3)).await.unwrap();
    service
        .link(sent(beta, other_repo, 3))
        .await
        .expect("a milestone has a number in each repository");

    let rows = service.in_repo(repo).await.unwrap();
    assert_eq!(rows.len(), 2);
    let (first, now) = &rows[0];
    assert_eq!((first.milestone_id, first.repo_id), (beta, repo));
    assert_eq!(first.number, 3);
    assert_eq!(first.url, "https://github.com/acme/widgets/milestone/3");
    assert_eq!((first.title.as_str(), now.as_str()), ("Beta", "Beta"));
    assert!(!first.created_at.is_empty());
    let (second, now) = &rows[1];
    assert_eq!((second.milestone_id, second.number), (gamma, 4));
    assert_eq!((second.title.as_str(), now.as_str()), ("Beta", "Gamma"));
}

#[tokio::test]
async fn a_milestone_has_one_number_and_a_number_one_milestone() {
    let (db, workspace) = TestDb::new("hub-milestones-unique").await;
    let repo = repository(&db, workspace).await;
    let beta = milestone(&db, workspace, "Beta").await;
    let gamma = milestone(&db, workspace, "Gamma").await;
    let service = HubMilestoneService::new(&db);
    service.link(sent(beta, repo, 3)).await.unwrap();
    for (again, columns) in [
        (
            sent(beta, repo, 4),
            "hub_milestones.milestone_id, hub_milestones.repo_id",
        ),
        (
            sent(gamma, repo, 3),
            "hub_milestones.repo_id, hub_milestones.number",
        ),
    ] {
        let refused = format!("{:#}", service.link(again).await.unwrap_err());
        let expected = format!("UNIQUE constraint failed: {columns}");
        assert!(refused.contains(&expected), "{refused}");
    }
    assert_eq!(held(&db, repo).await, [(3, "Beta".into())]);
}

#[tokio::test]
async fn the_name_last_sent_is_recorded_on_one_row() {
    let (db, workspace) = TestDb::new("hub-milestones-title").await;
    let repo = repository(&db, workspace).await;
    let other_repo = repository(&db, workspace).await;
    let beta = milestone(&db, workspace, "Beta").await;
    let gamma = milestone(&db, workspace, "Gamma").await;
    let service = HubMilestoneService::new(&db);
    for row in [
        sent(beta, repo, 3),
        sent(gamma, repo, 4),
        sent(beta, other_repo, 3),
    ] {
        service.link(row).await.unwrap();
    }
    service.set_title(beta, repo, "Delta").await.unwrap();
    assert_eq!(
        held(&db, repo).await,
        [(3, "Delta".into()), (4, "Beta".into())]
    );
    assert_eq!(held(&db, other_repo).await, [(3, "Beta".into())]);
}

#[tokio::test]
async fn a_row_goes_with_its_milestone_and_with_its_repository() {
    let (db, workspace) = TestDb::new("hub-milestones-cascade").await;
    let repo = repository(&db, workspace).await;
    let other_repo = repository(&db, workspace).await;
    let beta = milestone(&db, workspace, "Beta").await;
    let gamma = milestone(&db, workspace, "Gamma").await;
    let service = HubMilestoneService::new(&db);
    for row in [
        sent(beta, repo, 3),
        sent(gamma, repo, 4),
        sent(gamma, other_repo, 3),
    ] {
        service.link(row).await.unwrap();
    }
    sqlx::query("delete from milestones where id = ?")
        .bind(beta)
        .execute(&db.pool)
        .await
        .unwrap();
    assert_eq!(held(&db, repo).await, [(4, "Beta".into())]);
    sqlx::query("delete from repos where id = ?")
        .bind(repo)
        .execute(&db.pool)
        .await
        .unwrap();
    // Counted in the table: the reader joins the milestones.
    let left: Vec<Uuid> = sqlx::query_scalar("select repo_id from hub_milestones")
        .fetch_all(&db.pool)
        .await
        .unwrap();
    assert_eq!(left, [other_repo]);
}
