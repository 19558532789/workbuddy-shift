use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use uuid::Uuid;

use crate::modules::{account, locks};

use super::{
    links::{self, PendingProject, ProjectLink},
    model::*,
    plan,
    remote::ProjectRemote,
    sessions, storage,
};

const PREVIEW_LIFETIME: Duration = Duration::from_secs(15 * 60);
type PreviewCache = Mutex<HashMap<String, (Instant, PreparedPreview)>>;
static PREVIEWS: OnceLock<PreviewCache> = OnceLock::new();

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct PreparedPreview {
    pub request: PreviewRequest,
    pub source: ProjectRef,
    pub target: Option<ProjectRef>,
    pub target_account: ProjectAccount,
    pub source_configuration: Configuration,
    pub target_configuration: Option<Configuration>,
    pub baseline: Option<ProjectLink>,
    pub pending: Option<PendingProject>,
    pub sessions: Vec<ProjectSession>,
}

pub(super) async fn build(request: PreviewRequest) -> Result<PreparedPreview, String> {
    validate_project_id(&request.source_project_id)?;
    if let Some(id) = &request.target_project_id {
        validate_project_id(id)?;
    }
    let source_account = get_account(&request.source_account_id)?;
    let target_account = get_account(&request.target_account_id)?;
    let source_identity = identity(&source_account)?;
    let target_identity = identity(&target_account)?;
    if source_identity.variant != target_identity.variant {
        return Err("项目复制目前仅支持同档位的 WorkBuddy 账号".into());
    }
    if source_identity == target_identity
        || account::get_str(&source_account, "uid") == account::get_str(&target_account, "uid")
    {
        return Err("请选择不同的来源和目标账号".into());
    }
    let source = ProjectRef {
        account: source_identity.clone(),
        project_id: request.source_project_id.clone(),
    };
    let state = links::load()?;
    let baseline = state
        .links
        .iter()
        .find(|link| link.from(&source, &target_identity).is_some())
        .cloned();
    let pending = state.pending(&source, &target_identity).cloned();
    let linked_target = baseline
        .as_ref()
        .and_then(|link| link.from(&source, &target_identity))
        .map(|entry| entry.0);
    let known_target = pending
        .as_ref()
        .and_then(|op| op.target.as_ref())
        .or(linked_target);
    if let (Some(known), Some(selected)) = (known_target, request.target_project_id.as_ref()) {
        if known.project_id != *selected {
            return Err("该项目已关联目标账号的另一个项目".into());
        }
    }
    if known_target.is_none()
        && request.target_project_id.is_none()
        && pending.as_ref().is_some_and(|op| op.create_attempted)
    {
        return Err("上次创建结果未能确认，请在目标项目列表里选择已创建的项目后继续".into());
    }
    let target = known_target.cloned().or_else(|| {
        request.target_project_id.as_ref().map(|id| ProjectRef {
            account: target_identity.clone(),
            project_id: id.clone(),
        })
    });
    if let Some(target) = &target {
        if target.project_id == source.project_id {
            return Err("两个账号访问的是同一个共享项目，请选择独立的目标项目".into());
        }
        let already_paired = state.links.iter().any(|link| {
            link.from(target, &source.account)
                .is_some_and(|(other, _, _)| other != &source)
        });
        let in_progress = state
            .pending
            .iter()
            .any(|op| op.target.as_ref() == Some(target) && op.source != source);
        if already_paired || in_progress {
            return Err("目标项目已经关联另一个来源项目".into());
        }
    }
    let source_remote = ProjectRemote::new(&source_account, source_identity)?;
    let target_remote = ProjectRemote::new(&target_account, target_identity.clone())?;
    let source_config = storage::snapshot(&source_remote, &source.project_id);
    let target_config = async {
        match &target {
            Some(reference) => storage::snapshot(&target_remote, &reference.project_id)
                .await
                .map(Some),
            None => Ok(None),
        }
    };
    let (source_configuration, target_configuration) =
        tokio::try_join!(source_config, target_config)?;
    let project_id = source.project_id.clone();
    let target_id = target
        .as_ref()
        .map(|reference| reference.project_id.clone());
    let rows = tokio::task::spawn_blocking(move || {
        sessions::preview(
            &source_account,
            &target_account,
            &project_id,
            target_id.as_deref(),
        )
    })
    .await
    .map_err(|_| "无法读取项目会话".to_string())??;
    Ok(PreparedPreview {
        request,
        source,
        target,
        target_account: target_identity,
        source_configuration,
        target_configuration,
        baseline,
        pending,
        sessions: rows,
    })
}

impl PreparedPreview {
    pub(super) fn bases(&self) -> Option<(&Configuration, &Configuration)> {
        self.baseline
            .as_ref()?
            .from(&self.source, &self.target_account)
            .map(|(_, left, right)| (left, right))
    }

    pub(super) fn changes(&self) -> Vec<Change> {
        plan::changes(
            &self.source_configuration,
            self.target_configuration.as_ref(),
            self.bases(),
        )
    }

    pub(super) fn view(&self, preview_token: String) -> ProjectPreview {
        let mut warnings = Vec::new();
        if self
            .source_configuration
            .experts
            .iter()
            .chain(&self.source_configuration.skills)
            .any(Resource::is_custom)
        {
            warnings
                .push("自建专家和技能需要 WorkBuddy 提供定义包，并通过目标项目的导入检查。".into());
        }
        if self.pending.is_some() {
            warnings.push("发现上次未完成的项目操作，将继续使用同一个目标项目。".into());
        }
        ProjectPreview {
            preview_token,
            source: self.source.clone(),
            target: self.target.clone(),
            project_name: self.source_configuration.name.clone(),
            changes: self.changes(),
            sessions: self.sessions.clone(),
            warnings,
            resumable: self.pending.is_some(),
        }
    }
}

pub(super) fn store(preview: PreparedPreview) -> Result<ProjectPreview, String> {
    let mut cache = locks::guard(
        PREVIEWS.get_or_init(|| Mutex::new(HashMap::new())),
        "项目同步预览",
    )?;
    cache.retain(|_, (time, _)| time.elapsed() < PREVIEW_LIFETIME);
    if cache.len() >= 32 {
        if let Some(oldest) = cache
            .iter()
            .min_by_key(|(_, (time, _))| *time)
            .map(|(key, _)| key.clone())
        {
            cache.remove(&oldest);
        }
    }
    let token = Uuid::new_v4().to_string();
    let view = preview.view(token.clone());
    cache.insert(token, (Instant::now(), preview));
    Ok(view)
}

pub(super) fn take(token: &str) -> Result<PreparedPreview, String> {
    let mut cache = locks::guard(
        PREVIEWS.get_or_init(|| Mutex::new(HashMap::new())),
        "项目同步预览",
    )?;
    cache
        .remove(token)
        .filter(|(time, _)| time.elapsed() < PREVIEW_LIFETIME)
        .map(|(_, preview)| preview)
        .ok_or_else(|| "项目预览已失效，请刷新后再试".into())
}

pub(super) fn get_account(id: &str) -> Result<Value, String> {
    let account = account::find_account(id).ok_or_else(|| "WorkBuddy 账号不存在".to_string())?;
    if account::get_str(&account, "id").as_deref() != Some(id) {
        return Err("请选择账号库中的 WorkBuddy 账号".into());
    }
    Ok(account)
}

pub(super) fn identity(account: &Value) -> Result<ProjectAccount, String> {
    account::get_str(account, "uid")
        .filter(|uid| !uid.trim().is_empty())
        .ok_or_else(|| "WorkBuddy 账号缺少用户标识，请重新登录".to_string())?;
    Ok(ProjectAccount {
        account_id: account::get_str(account, "id")
            .ok_or_else(|| "WorkBuddy 账号缺少标识".to_string())?,
        variant: account::variant_of(account),
        tenant_id: account::enterprise_id_of(account).unwrap_or_default(),
    })
}
