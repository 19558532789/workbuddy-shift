use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::modules::variant::WbVariant;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectAccount {
    pub account_id: String,
    pub variant: WbVariant,
    #[serde(skip_serializing_if = "String::is_empty", default)]
    pub tenant_id: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRef {
    pub account: ProjectAccount,
    pub project_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSummary {
    #[serde(alias = "project_id")]
    pub project_id: String,
    pub name: String,
    #[serde(default)]
    pub role: String,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Configuration {
    pub name: String,
    pub instructions: String,
    pub experts: Vec<Resource>,
    pub skills: Vec<Resource>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Resource {
    pub id: String,
    pub name: String,
    pub provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

impl Resource {
    pub(super) fn is_custom(&self) -> bool {
        self.provider == "custom"
    }

    pub(super) fn same_identity(&self, other: &Self) -> bool {
        if self.provider != other.provider {
            return false;
        }
        if !self.is_custom() {
            return self.id == other.id;
        }
        self.origin() == other.origin()
    }

    pub(super) fn origin(&self) -> &str {
        if self.is_custom() {
            self.source_id.as_deref().unwrap_or(&self.id)
        } else {
            &self.id
        }
    }

    pub(super) fn same_definition(&self, other: &Self) -> bool {
        self.same_identity(other)
            && self.version == other.version
            && self.name == other.name
            && self.description == other.description
    }

    pub(super) fn ready(&self) -> bool {
        self.status
            .as_deref()
            .is_none_or(|status| status.eq_ignore_ascii_case("ready"))
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewRequest {
    pub source_account_id: String,
    pub source_project_id: String,
    pub target_account_id: String,
    #[serde(default)]
    pub target_project_id: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyRequest {
    pub preview_token: String,
    pub fields: Vec<Field>,
    #[serde(default)]
    pub resource_keys: Vec<String>,
    pub session_ids: Vec<String>,
    #[serde(default)]
    pub acknowledged_removals: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Field {
    Name,
    Instructions,
    Experts,
    Skills,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChangeState {
    Equal,
    SourceChanged,
    TargetChanged,
    Conflict,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub field: Field,
    pub state: ChangeState,
    pub source: Value,
    pub target: Value,
    pub removes_bindings: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_key: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSession {
    pub id: String,
    pub title: String,
    pub cwd: String,
    pub has_history: bool,
    pub target_project_bound: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync: Option<SessionUpdate>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUpdate {
    pub group_id: String,
    pub source_member_id: String,
    pub target_member_id: String,
    pub available_mode: Option<String>,
    pub state: String,
    pub record_count: Value,
    pub extra_target_count: Option<u64>,
    #[serde(skip)]
    pub preview_token: Option<String>,
}

impl Eq for SessionUpdate {}

impl PartialEq for SessionUpdate {
    fn eq(&self, other: &Self) -> bool {
        self.group_id == other.group_id
            && self.source_member_id == other.source_member_id
            && self.target_member_id == other.target_member_id
            && self.available_mode == other.available_mode
            && self.state == other.state
            && self.record_count == other.record_count
            && self.extra_target_count == other.extra_target_count
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectPreview {
    pub preview_token: String,
    pub source: ProjectRef,
    pub target: Option<ProjectRef>,
    pub project_name: String,
    pub changes: Vec<Change>,
    pub sessions: Vec<ProjectSession>,
    pub warnings: Vec<String>,
    pub resumable: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectReport {
    pub target_project_id: String,
    pub project_name: String,
    pub created: bool,
    pub applied_fields: Vec<Field>,
    pub sessions_bound: usize,
    pub sessions_synced: usize,
}

pub(super) fn validate_project_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.len() > 160
        || id.starts_with("local_")
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return Err("项目标识不受支持".into());
    }
    Ok(())
}
