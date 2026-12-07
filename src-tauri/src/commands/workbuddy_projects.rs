use wb_shift_core::modules::workbuddy_projects::{
    self, ApplyRequest, PreviewRequest, ProjectPreview, ProjectReport, ProjectSummary,
};

#[tauri::command(rename_all = "camelCase")]
pub async fn list_workbuddy_projects(account_id: String) -> Result<Vec<ProjectSummary>, String> {
    workbuddy_projects::list(&account_id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn list_switch_workbuddy_projects(
    account_id: String,
) -> Result<serde_json::Value, String> {
    workbuddy_projects::list_for_switch(&account_id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn preview_workbuddy_project(request: PreviewRequest) -> Result<ProjectPreview, String> {
    workbuddy_projects::preview_sync(request).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn apply_workbuddy_project(
    request: ApplyRequest,
    switch_target_account_id: Option<String>,
) -> Result<ProjectReport, String> {
    tauri::async_runtime::spawn(async move {
        match switch_target_account_id {
            Some(account_id) => workbuddy_projects::apply_for_switch(request, &account_id).await,
            None => workbuddy_projects::apply_sync(request).await,
        }
    })
    .await
    .map_err(|_| "项目同步任务中断".to_string())?
}
