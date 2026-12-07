use reqwest::Method;
use serde_json::Value;
use std::time::Duration;

use super::model::{validate_project_id, Resource};
use super::remote::{response_items, text, ProjectRemote};
use super::resource_metadata::{parse_resource, Kind};

pub(super) struct Package {
    pub(super) definition: Resource,
    pub(super) archive: Vec<u8>,
}

pub(super) async fn fetch_package(
    remote: &ProjectRemote<'_>,
    project_id: &str,
    definition: &Resource,
    kind: Kind,
    total_bytes: &mut usize,
) -> Result<Package, String> {
    validate_project_id(&definition.id)?;
    let url = match kind {
        Kind::Experts => {
            let data = remote
                .json(
                    Method::GET,
                    Some(project_id),
                    &["experts", "custom", &definition.id, "download-url"],
                    None,
                    &[],
                )
                .await?;
            text(&data, &["downloadUrl", "download_url"])
        }
        Kind::Skills => {
            let data = remote
                .json(
                    Method::GET,
                    Some(project_id),
                    &["skills", "manifest-preview"],
                    None,
                    &[],
                )
                .await?;
            data["skills"].as_array().and_then(|items| {
                let mut matching = items.iter().filter(|entry| {
                    entry["source"] == "project_custom" && entry["name"] == definition.id
                });
                let item = matching.next()?;
                if matching.next().is_some() {
                    return None;
                }
                text(item, &["downloadUrl", "download_url"])
            })
        }
    }
    .ok_or_else(|| {
        format!(
            "自建{}「{}」没有可迁移的定义包，请在 WorkBuddy 导入后重新预览",
            kind.label(),
            definition.name
        )
    })?;
    let archive = remote.download(&url).await?;
    *total_bytes += archive.len();
    if *total_bytes > 2 * super::remote::PACKAGE_LIMIT {
        return Err("待处理的自建资源超出本次操作的大小上限".into());
    }
    Ok(Package {
        definition: definition.clone(),
        archive,
    })
}

pub(super) fn archive_extension(archive: &[u8]) -> &'static str {
    if archive.starts_with(b"PK") {
        "zip"
    } else {
        "tar.gz"
    }
}

pub(super) async fn wait_for_import(
    remote: &ProjectRemote<'_>,
    target_id: &str,
    kind: Kind,
    item: &Value,
) -> Result<(), String> {
    let item = parse_resource(item, kind, true)?;
    if item.ready() {
        return Ok(());
    }
    validate_project_id(&item.id)?;
    for _ in 0..12 {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let response = remote
            .json(
                Method::GET,
                Some(target_id),
                &[kind.route(), "custom"],
                None,
                &[],
            )
            .await?;
        let row = response_items(&response)?.iter().find(|row| {
            parse_resource(row, kind, true).is_ok_and(|resource| resource.id == item.id)
        });
        let status = row.and_then(|row| text(row, &["status"]));
        match status.as_deref() {
            Some("ready") => return Ok(()),
            None | Some("pending" | "checking" | "processing" | "scanning") => {}
            _ => break,
        }
    }
    Err(format!(
        "自建{}尚未通过目标项目的导入检查。重新预览可继续已有项目。",
        kind.label()
    ))
}
