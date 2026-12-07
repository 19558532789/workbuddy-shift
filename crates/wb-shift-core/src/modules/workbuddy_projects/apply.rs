use uuid::Uuid;

use crate::modules::{account, config};

use super::{
    links::{self, PendingProject, ProjectLink},
    model::*,
    plan,
    preview::{self, PreparedPreview},
    remote::ProjectRemote,
    resource_metadata::Kind,
    resources, sessions, storage,
};

pub(super) async fn apply(
    request: ApplyRequest,
    during_switch: Option<&str>,
) -> Result<ProjectReport, String> {
    let planned = preview::take(&request.preview_token)?;
    let _lock = links::lock()?;
    let fresh = preview::build(planned.request.clone()).await?;
    if planned != fresh {
        return Err("项目或会话在预览后发生变化，请刷新后再试".into());
    }
    let source = preview::get_account(&fresh.source.account.account_id)?;
    let target = preview::get_account(&fresh.target_account.account_id)?;
    if let Some(account_id) = during_switch {
        let current = crate::modules::session::current_user_uid(fresh.source.account.variant);
        if fresh.target_account.account_id != account_id
            || current.is_none()
            || current != account::get_str(&source, "uid")
        {
            return Err("项目的来源或目标与本次切号不一致，请刷新预览".into());
        }
    }
    let changes = fresh.changes();
    let selected = validate(&planned, &request, &changes)?;
    if !selected.is_empty() {
        sessions::ensure_target_available(&target)?;
    }

    let source_remote = ProjectRemote::new(&source, fresh.source.account.clone())?;
    let target_remote = ProjectRemote::new(&target, fresh.target_account.clone())?;
    let empty = Configuration::default();
    let before = fresh.target_configuration.as_ref().unwrap_or(&empty);
    let desired = plan::desired(&fresh.source_configuration, before, &request);
    let experts_changed = changes
        .iter()
        .any(|change| change.field == Field::Experts && plan::selected(change, &request));
    let skills_changed = changes
        .iter()
        .any(|change| change.field == Field::Skills && plan::selected(change, &request));
    let expert_import = prepare(
        &fresh,
        (&source_remote, &target_remote),
        (&desired.experts, &before.experts),
        experts_changed.then_some(Kind::Experts),
    )
    .await?;
    let skill_import = prepare(
        &fresh,
        (&source_remote, &target_remote),
        (&desired.skills, &before.skills),
        skills_changed.then_some(Kind::Skills),
    )
    .await?;

    let mut state = links::load()?;
    let mut operation = fresh.pending.clone().unwrap_or_else(|| PendingProject {
        source: fresh.source.clone(),
        target_account: fresh.target_account.clone(),
        target: None,
        create_attempted: false,
        operation_id: Uuid::new_v4().to_string(),
    });
    let state_backup = links::root()
        .join("operations")
        .join(&operation.operation_id);
    std::fs::create_dir_all(&state_backup)
        .map_err(|error| format!("项目备份目录创建失败：{error}"))?;
    let local_backup = state_backup.join(format!("before-{}.json", Uuid::new_v4()));
    let snapshot =
        serde_json::to_string(&fresh.target_configuration).map_err(|error| error.to_string())?;
    config::atomic_write(&local_backup, &snapshot)
        .map_err(|error| format!("项目配置备份失败：{error}"))?;
    let resource_backup = state_backup.join(format!("resources-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&resource_backup)
        .map_err(|error| format!("项目资源备份目录创建失败：{error}"))?;
    if let Some(import) = &expert_import {
        import.backup_removals(&resource_backup, Kind::Experts)?;
    }
    if let Some(import) = &skill_import {
        import.backup_removals(&resource_backup, Kind::Skills)?;
    }

    let created = fresh.target.is_none();
    let target_ref = match fresh.target.clone() {
        Some(target) => target,
        None => {
            operation.create_attempted = true;
            state = state.save_pending(&operation)?;
            let summary = storage::create(&target_remote, &fresh.source_configuration).await?;
            ProjectRef {
                account: fresh.target_account.clone(),
                project_id: summary.project_id,
            }
        }
    };
    operation.target = Some(target_ref.clone());
    state = state.save_pending(&operation)?;

    let target_id = &target_ref.project_id;
    if !created {
        let config = &fresh.source_configuration;
        storage::update_metadata(
            &target_remote,
            target_id,
            request
                .fields
                .contains(&Field::Name)
                .then_some(config.name.as_str()),
            request
                .fields
                .contains(&Field::Instructions)
                .then_some(config.instructions.as_str()),
        )
        .await?;
    }
    if let Some(expert_import) = expert_import {
        expert_import
            .apply(&target_remote, target_id, Kind::Experts, &before.experts)
            .await?;
    }
    if let Some(skill_import) = skill_import {
        skill_import
            .apply(&target_remote, target_id, Kind::Skills, &before.skills)
            .await?;
    }
    let after = storage::snapshot(&target_remote, target_id).await?;
    if plan::changes(&desired, Some(&after), None)
        .iter()
        .any(|change| {
            (plan::selected(change, &request) || created) && change.state != ChangeState::Equal
        })
    {
        return Err("WorkBuddy 尚未确认全部项目配置，请检查缺失项并刷新预览".into());
    }
    let project_backup = state_backup.join(format!("sessions-{}", Uuid::new_v4()));
    let project_id = target_id.clone();
    let selected: Vec<_> = selected.into_iter().cloned().collect();
    let result = tokio::task::spawn_blocking(move || {
        sessions::apply(&source, &target, &project_id, &selected, &project_backup)
    })
    .await
    .map_err(|_| "项目会话写入任务中断".to_string())??;
    let (left_base, right_base) = plan::advance_baseline(
        fresh.bases(),
        &fresh.source_configuration,
        &after,
        &changes,
        &request,
    );
    state.finish(
        &operation,
        ProjectLink {
            left: fresh.source,
            right: target_ref.clone(),
            left_base,
            right_base,
        },
    )?;
    let mut applied_fields = request.fields;
    if experts_changed {
        applied_fields.push(Field::Experts);
    }
    if skills_changed {
        applied_fields.push(Field::Skills);
    }
    Ok(ProjectReport {
        target_project_id: target_ref.project_id,
        project_name: after.name,
        created,
        applied_fields,
        sessions_bound: result.bound,
        sessions_synced: result.synced,
    })
}

fn validate<'a>(
    preview: &'a PreparedPreview,
    request: &ApplyRequest,
    changes: &[Change],
) -> Result<Vec<&'a ProjectSession>, String> {
    if request.fields.len() > 2
        || request.resource_keys.len() > 500
        || request.session_ids.len() > 250
    {
        return Err("本次选择超出项目操作范围".into());
    }
    if request.fields.iter().enumerate().any(|(i, field)| {
        !matches!(field, Field::Name | Field::Instructions) || request.fields[..i].contains(field)
    }) {
        return Err("项目设置包含重复选项".into());
    }
    if request.resource_keys.iter().enumerate().any(|(i, key)| {
        request.resource_keys[..i].contains(key)
            || !changes
                .iter()
                .any(|change| change.resource_key.as_ref() == Some(key))
    }) {
        return Err("选择包含未预览或重复的项目资源".into());
    }
    if changes
        .iter()
        .any(|change| change.removes_bindings && plan::selected(change, request))
        && !request.acknowledged_removals
    {
        return Err("需确认解除目标项目已有的专家或技能绑定".into());
    }
    if preview.target.is_none()
        && changes
            .iter()
            .any(|change| change.state != ChangeState::Equal && !plan::selected(change, request))
    {
        return Err("首次复制需包含项目绑定的专家和技能".into());
    }
    let mut selected = Vec::new();
    for id in &request.session_ids {
        let row = preview
            .sessions
            .iter()
            .find(|row| row.id == *id && row.blocked.is_none())
            .ok_or_else(|| "选择包含项目以外或当前不可复制的会话".to_string())?;
        if selected.contains(&row) {
            return Err("项目会话包含重复选项".into());
        }
        selected.push(row);
    }
    Ok(selected)
}

async fn prepare(
    preview: &PreparedPreview,
    (source_remote, target_remote): (&ProjectRemote<'_>, &ProjectRemote<'_>),
    (desired, before): (&[Resource], &[Resource]),
    kind: Option<Kind>,
) -> Result<Option<resources::PreparedResources>, String> {
    let Some(kind) = kind else {
        return Ok(None);
    };
    let target_side = preview
        .target
        .as_ref()
        .map(|target| (target_remote, target.project_id.as_str(), before));
    resources::prepare(
        (source_remote, &preview.source.project_id, desired),
        target_side,
        kind,
    )
    .await
    .map(Some)
}
