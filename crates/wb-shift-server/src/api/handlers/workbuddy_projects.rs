use axum::{
    extract::{rejection::JsonRejection, Query},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::Serialize;
use std::collections::HashMap;
use wb_shift_core::modules::workbuddy_projects;

use crate::api::{
    invalid_body, json_err, parse_body, WorkBuddyProjectApplyRequest,
    WorkBuddyProjectPreviewRequest,
};

pub(crate) async fn api_list_workbuddy_projects(
    Query(args): Query<HashMap<String, String>>,
) -> Response {
    result(workbuddy_projects::list(args.get("accountId").map_or("", String::as_str)).await)
}

pub(crate) async fn api_list_switch_workbuddy_projects(
    Query(args): Query<HashMap<String, String>>,
) -> Response {
    // accountId = 要读取项目的那个账号；targetAccountId 只作为旧前端的兼容参数。
    let account_id = args
        .get("accountId")
        .or_else(|| args.get("targetAccountId"))
        .map_or("", String::as_str);
    result(workbuddy_projects::list_for_switch(account_id).await)
}

pub(crate) async fn api_preview_workbuddy_project(
    payload: Result<Json<WorkBuddyProjectPreviewRequest>, JsonRejection>,
) -> Response {
    let body = match parse_body(payload) {
        Ok(body) => body,
        Err(error) => return invalid_body(error),
    };
    result(workbuddy_projects::preview_sync(body.request).await)
}

pub(crate) async fn api_apply_workbuddy_project(
    payload: Result<Json<WorkBuddyProjectApplyRequest>, JsonRejection>,
) -> Response {
    let body = match parse_body(payload) {
        Ok(body) => body,
        Err(error) => return invalid_body(error),
    };
    // The local client may disconnect while a cloud write is already in flight.
    match tokio::spawn(async move {
        match body.switch_target_account_id {
            Some(account_id) => {
                workbuddy_projects::apply_for_switch(body.request, &account_id).await
            }
            None => workbuddy_projects::apply_sync(body.request).await,
        }
    })
    .await
    {
        Ok(value) => result(value),
        Err(_) => json_err("项目同步任务中断".into(), StatusCode::INTERNAL_SERVER_ERROR),
    }
}

fn result<T: Serialize>(result: Result<T, String>) -> Response {
    match result {
        Ok(value) => Json(value).into_response(),
        Err(error) => json_err(error, StatusCode::BAD_REQUEST),
    }
}
