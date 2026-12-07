use reqwest::Method;
use serde_json::{json, Value};

use super::model::{validate_project_id, Configuration, ProjectSummary};
use super::remote::{text, ProjectRemote};
use super::resource_metadata::{self, Kind};

pub(super) async fn snapshot(
    remote: &ProjectRemote<'_>,
    id: &str,
) -> Result<Configuration, String> {
    let detail = remote.json(Method::GET, Some(id), &[], None, &[]).await?;
    let summary = summary(&detail)?;
    if summary.project_id != id {
        return Err("WorkBuddy 返回了不同的项目，已停止".into());
    }
    let (experts, skills) = tokio::try_join!(
        resource_metadata::list(remote, id, Kind::Experts),
        resource_metadata::list(remote, id, Kind::Skills),
    )?;
    Ok(Configuration {
        name: summary.name,
        instructions: text(&detail, &["instructions", "instruction"]).unwrap_or_default(),
        experts,
        skills,
    })
}

pub(super) fn summary(detail: &Value) -> Result<ProjectSummary, String> {
    let summary = ProjectSummary {
        project_id: text(detail, &["projectId", "project_id"])
            .ok_or_else(|| "WorkBuddy 没有返回原生项目 ID".to_string())?,
        name: text(detail, &["name"]).ok_or_else(|| "WorkBuddy 没有返回项目名称".to_string())?,
        role: text(detail, &["role"]).unwrap_or_default(),
    };
    validate_project_id(&summary.project_id)?;
    Ok(summary)
}

pub(super) async fn create(
    remote: &ProjectRemote<'_>,
    source: &Configuration,
) -> Result<ProjectSummary, String> {
    let body = json!({
        "name": source.name,
        "instructions": source.instructions,
        "enableFullyMigrated": true
    });
    let data = remote
        .json(Method::POST, None, &[], Some(body), &[])
        .await?;
    summary(&data)
}

pub(super) async fn update_metadata(
    remote: &ProjectRemote<'_>,
    id: &str,
    name: Option<&str>,
    instructions: Option<&str>,
) -> Result<(), String> {
    let mut body = serde_json::Map::new();
    if let Some(name) = name {
        body.insert("name".into(), json!(name));
    }
    if let Some(instructions) = instructions {
        body.insert("instructions".into(), json!(instructions));
    }
    if !body.is_empty() {
        remote
            .json(Method::PATCH, Some(id), &[], Some(Value::Object(body)), &[])
            .await?;
    }
    Ok(())
}
