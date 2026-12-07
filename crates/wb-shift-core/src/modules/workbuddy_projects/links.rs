use serde::{Deserialize, Serialize};
use std::{io::ErrorKind, path::PathBuf};

use crate::modules::{config, session_link};

use super::model::{Configuration, ProjectAccount, ProjectRef};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(super) struct ProjectLink {
    pub left: ProjectRef,
    pub right: ProjectRef,
    pub left_base: Configuration,
    pub right_base: Configuration,
}

impl ProjectLink {
    pub(super) fn from<'a>(
        &'a self,
        source: &ProjectRef,
        target: &ProjectAccount,
    ) -> Option<(&'a ProjectRef, &'a Configuration, &'a Configuration)> {
        if self.left == *source && self.right.account == *target {
            Some((&self.right, &self.left_base, &self.right_base))
        } else if self.right == *source && self.left.account == *target {
            Some((&self.left, &self.right_base, &self.left_base))
        } else {
            None
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(super) struct PendingProject {
    pub source: ProjectRef,
    pub target_account: ProjectAccount,
    pub target: Option<ProjectRef>,
    /// A POST without a confirmed ID must be resolved by selecting an existing project.
    pub create_attempted: bool,
    pub operation_id: String,
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct State {
    #[serde(default)]
    pub links: Vec<ProjectLink>,
    #[serde(default)]
    pub pending: Vec<PendingProject>,
}

#[derive(Serialize, Deserialize)]
struct Document {
    version: u32,
    state: State,
}

pub(super) fn root() -> PathBuf {
    config::store_dir().join("workbuddy-projects")
}

pub(super) fn lock() -> Result<session_link::FileLock, String> {
    session_link::try_lock_file(&root().join("apply.lock"))
        .map_err(|err| err.message("WorkBuddy 项目同步"))
}

pub(super) fn load() -> Result<State, String> {
    match std::fs::read_to_string(root().join("state.json")) {
        Ok(text) => {
            let document: Document = serde_json::from_str(&text)
                .map_err(|_| "项目关联文件无法读取，已保留现场".to_string())?;
            if document.version == 1 {
                Ok(document.state)
            } else {
                Err("当前版本无法读取已有项目关联文件".into())
            }
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(State::default()),
        Err(error) => Err(format!("项目关联文件无法读取：{error}")),
    }
}

impl State {
    pub(super) fn save(self) -> Result<Self, String> {
        let document = Document {
            version: 1,
            state: self,
        };
        let text = serde_json::to_string(&document).map_err(|error| error.to_string())?;
        config::atomic_write(&root().join("state.json"), &text)
            .map_err(|error| format!("项目关联进度无法保存：{error}"))?;
        Ok(document.state)
    }

    pub(super) fn pending(
        &self,
        source: &ProjectRef,
        target: &ProjectAccount,
    ) -> Option<&PendingProject> {
        self.pending
            .iter()
            .find(|op| op.source == *source && op.target_account == *target)
    }

    pub(super) fn save_pending(mut self, operation: &PendingProject) -> Result<Self, String> {
        self.pending
            .retain(|op| op.operation_id != operation.operation_id);
        self.pending.push(operation.clone());
        self.save()
    }

    pub(super) fn finish(
        mut self,
        operation: &PendingProject,
        link: ProjectLink,
    ) -> Result<(), String> {
        self.pending
            .retain(|op| op.operation_id != operation.operation_id);
        self.links
            .retain(|item| item.from(&link.left, &link.right.account).is_none());
        self.links.push(link);
        self.save().map(|_| ())
    }
}
