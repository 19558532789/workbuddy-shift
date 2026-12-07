//! Native WorkBuddy project copying and directional synchronization.

mod apply;
pub(crate) mod cache;
mod links;
mod model;
mod plan;
mod preview;
mod remote;
mod resource_metadata;
mod resource_package;
mod resource_plan;
mod resources;
mod sessions;
mod storage;
#[cfg(test)]
mod tests;

pub use model::{
    ApplyRequest, Field, PreviewRequest, ProjectPreview, ProjectReport, ProjectSummary,
};

pub async fn list(account_id: &str) -> Result<Vec<ProjectSummary>, String> {
    let account = preview::get_account(account_id)?;
    let identity = preview::identity(&account)?;
    remote::ProjectRemote::new(&account, identity)?.list().await
}

pub async fn list_for_switch(account_id: &str) -> Result<serde_json::Value, String> {
    // 列出**传入账号**的项目：切号弹窗传当前登录账号（源），独立「项目同步」对话框
    // 传用户选中的来源/目标账号。调用方必须自己保证 account_id 是它想读的那个账号，
    // 这里不再用「当前登录」兜底（否则目标账号的下拉会列出源账号的项目）。
    let projects = list(account_id).await?;
    Ok(serde_json::json!({ "sourceAccountId": account_id, "projects": projects }))
}

pub async fn preview_sync(request: PreviewRequest) -> Result<ProjectPreview, String> {
    preview::store(preview::build(request).await?)
}

pub async fn apply_sync(request: ApplyRequest) -> Result<ProjectReport, String> {
    apply::apply(request, None).await
}

pub async fn apply_for_switch(
    request: ApplyRequest,
    target_account_id: &str,
) -> Result<ProjectReport, String> {
    apply::apply(request, Some(target_account_id)).await
}
