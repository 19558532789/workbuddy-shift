use reqwest::{multipart, Method};
use serde_json::json;
use std::path::Path;

use super::model::Resource;
use super::remote::ProjectRemote;
use super::resource_metadata::Kind;
use super::resource_package::{archive_extension, fetch_package, wait_for_import, Package};

pub(super) struct PreparedResources {
    public: Vec<Resource>,
    packages: Vec<Package>,
    remove: Vec<Package>,
}

pub(super) async fn prepare(
    source_side: (&ProjectRemote<'_>, &str, &[Resource]),
    target_side: Option<(&ProjectRemote<'_>, &str, &[Resource])>,
    kind: Kind,
) -> Result<PreparedResources, String> {
    let (source_remote, source_id, source) = source_side;
    let target = target_side.map(|(_, _, target)| target).unwrap_or_default();
    let mut prepared = PreparedResources {
        public: source
            .iter()
            .filter(|item| !item.is_custom())
            .cloned()
            .collect(),
        packages: Vec::new(),
        remove: Vec::new(),
    };
    let mut total_bytes = 0;
    for definition in source.iter().filter(|item| item.is_custom()) {
        if let Some(existing) = target.iter().find(|item| item.same_definition(definition)) {
            if !existing.ready()
                && (existing.id != definition.id || existing.status != definition.status)
            {
                return Err(format!(
                    "目标的自建{}「{}」正在检查或未通过检查，请在 WorkBuddy 查看状态后重新预览",
                    kind.label(),
                    definition.name
                ));
            }
            continue;
        }
        if !definition.ready() {
            return Err(format!(
                "自建{}「{}」仍在 WorkBuddy 导入检查中",
                kind.label(),
                definition.name
            ));
        }
        prepared.packages.push(
            fetch_package(source_remote, source_id, definition, kind, &mut total_bytes).await?,
        );
    }
    if let Some((remote, project_id, target)) = target_side {
        for definition in target.iter().filter(|item| item.is_custom()) {
            if source.iter().any(|item| item.same_definition(definition)) {
                continue;
            }
            prepared
                .remove
                .push(fetch_package(remote, project_id, definition, kind, &mut total_bytes).await?);
        }
    }
    Ok(prepared)
}

impl PreparedResources {
    pub(super) fn backup_removals(&self, dir: &Path, kind: Kind) -> Result<(), String> {
        for package in &self.remove {
            let filename = format!(
                "{}-{}.{}",
                kind.route(),
                package.definition.id,
                archive_extension(&package.archive)
            );
            crate::modules::config::atomic_write_bytes(&dir.join(filename), &package.archive)
                .map_err(|error| format!("项目自建资源备份失败：{error}"))?;
        }
        Ok(())
    }

    pub(super) async fn apply(
        self,
        remote: &ProjectRemote<'_>,
        target_id: &str,
        kind: Kind,
        previous: &[Resource],
    ) -> Result<(), String> {
        // 顺序：先更新公共资源、上传新增自建包，最后才删除目标多余的自建资源。
        // 上传/导入失败时目标已有资源仍完整，用户重试只需继续上传；反过来先删后传
        // 会在中途失败时把目标项目里原本可用的专家/技能删掉。
        let PreparedResources {
            public,
            packages,
            remove,
        } = self;
        // Market bindings and project-owned uploads use separate WorkBuddy endpoints.
        let previous_public = previous.iter().filter(|item| !item.is_custom());
        if public
            .iter()
            .map(|item| (&item.id, &item.provider))
            .ne(previous_public.map(|item| (&item.id, &item.provider)))
        {
            let body = match kind {
                Kind::Experts => {
                    json!({"expertIds": public.iter().map(|item| &item.id).collect::<Vec<_>>()})
                }
                Kind::Skills => json!({"skills": public.iter().map(|item| {
                    json!({
                        "skillId": item.id, "provider": item.provider,
                        "displayNameZh": item.name, "displayNameEn": item.name,
                        "descriptionZh": item.description.as_deref().unwrap_or_default(),
                        "descriptionEn": item.description.as_deref().unwrap_or_default(),
                    })
                }).collect::<Vec<_>>()}),
            };
            remote
                .json(
                    Method::PUT,
                    Some(target_id),
                    &[kind.route()],
                    Some(body),
                    &[],
                )
                .await?;
        }
        for package in packages {
            let Package {
                definition,
                archive,
            } = package;
            let extension = archive_extension(&archive);
            if matches!(kind, Kind::Experts) && extension != "zip" {
                return Err("WorkBuddy 自建专家需要 ZIP 格式定义包".into());
            }
            let source_id = definition.source_id.unwrap_or(definition.id);
            let source_key = match kind {
                Kind::Experts => "sourceId",
                Kind::Skills => "source_id",
            };
            let mut form = multipart::Form::new()
                .text("name", definition.name)
                .text(source_key, source_id)
                .part(
                    "file",
                    multipart::Part::bytes(archive).file_name(format!("resource.{extension}")),
                );
            if let Some(description) = definition.description {
                form = form.text("description", description);
            }
            if matches!(kind, Kind::Skills) {
                if let Some(version) = definition.version {
                    form = form.text("version", version);
                }
            }
            let result = remote.upload(target_id, kind.route(), form).await?;
            let item = result.get("item").ok_or_else(|| {
                format!("WorkBuddy 未确认自建{}导入，请刷新预览后继续", kind.label())
            })?;
            wait_for_import(remote, target_id, kind, item).await?;
        }
        // 最后删除目标多余的自建资源：上传失败时这一步还没发生，目标资源不会被提前破坏。
        for package in remove {
            remote
                .json(
                    Method::DELETE,
                    Some(target_id),
                    &[kind.route(), "custom", &package.definition.id],
                    None,
                    &[],
                )
                .await?;
        }
        Ok(())
    }
}
