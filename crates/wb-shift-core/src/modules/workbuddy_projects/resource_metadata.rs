use reqwest::Method;
use serde_json::Value;

use super::model::Resource;
use super::remote::{response_items, text, ProjectRemote};

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Experts,
    Skills,
}

impl Kind {
    pub(super) fn route(self) -> &'static str {
        match self {
            Self::Experts => "experts",
            Self::Skills => "skills",
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Experts => "专家",
            Self::Skills => "技能",
        }
    }
}

pub(super) async fn list(
    remote: &ProjectRemote<'_>,
    id: &str,
    kind: Kind,
) -> Result<Vec<Resource>, String> {
    let route = kind.route();
    let public_path = [route];
    let custom_path = [route, "custom"];
    let (public, custom) = tokio::try_join!(
        remote.json(Method::GET, Some(id), &public_path, None, &[]),
        remote.json(Method::GET, Some(id), &custom_path, None, &[]),
    )?;
    let mut resources = Vec::new();
    for (data, is_custom) in [(&public, false), (&custom, true)] {
        let items = response_items(data)?;
        if data
            .get("total")
            .and_then(Value::as_u64)
            .is_some_and(|count| count > items.len() as u64)
        {
            return Err(format!(
                "WorkBuddy 只返回了部分项目{}，请在客户端核对",
                kind.label()
            ));
        }
        for item in items {
            let resource = parse_resource(item, kind, is_custom)?;
            if let Some(index) = resources
                .iter()
                .position(|previous: &Resource| previous.id == resource.id)
            {
                resources[index] = resource;
            } else {
                resources.push(resource);
            }
        }
    }
    Ok(resources)
}

pub(super) fn parse_resource(item: &Value, kind: Kind, custom: bool) -> Result<Resource, String> {
    let ids: &[&str] = match (kind, custom) {
        (Kind::Experts, _) => &["expertId", "expert_id", "id"],
        (Kind::Skills, false) => &["skillId", "skill_id", "skillUid", "skill_uid", "id"],
        (Kind::Skills, true) => &["skillUid", "skill_uid", "skillId", "skill_id", "id"],
    };
    let id =
        text(item, ids).ok_or_else(|| format!("WorkBuddy 返回了无法识别的项目{}", kind.label()))?;
    Ok(Resource {
        name: text(
            item,
            &[
                "displayNameZh",
                "display_name_zh",
                "title",
                "name",
                "professionZh",
                "professionEn",
                "displayNameEn",
            ],
        )
        .unwrap_or_else(|| id.clone()),
        provider: if custom {
            "custom".into()
        } else {
            text(item, &["provider"]).unwrap_or_else(|| "market".into())
        },
        source_id: text(item, &["sourceId", "source_id"]),
        version: text(item, &["version", "fingerprint", "revision"]),
        description: text(item, &["description", "descriptionZh", "description_zh"]),
        status: custom.then(|| text(item, &["status"])).flatten(),
        id,
    })
}
