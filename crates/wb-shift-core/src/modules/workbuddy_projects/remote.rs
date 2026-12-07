//! Account-scoped transport for the project operations used by WorkBuddy desktop 5.12.

use reqwest::{header, Client, Method, Response, Url};
use serde_json::Value;
use std::time::Duration;

use crate::modules::{account, at_rest};

use super::model::{validate_project_id, ProjectAccount, ProjectSummary};

const PROJECT_PATH: &str = "/console/as/projects";
pub(super) const PACKAGE_LIMIT: usize = 20 * 1024 * 1024;
const JSON_LIMIT: usize = 4 * 1024 * 1024;

pub(super) struct ProjectRemote<'a> {
    account: &'a Value,
    identity: ProjectAccount,
    client: Client,
    origin: Url,
    client_version: String,
}

impl<'a> ProjectRemote<'a> {
    pub(super) fn new(account: &'a Value, identity: ProjectAccount) -> Result<Self, String> {
        let origin = Url::parse(identity.variant.api_endpoint())
            .map_err(|_| "WorkBuddy 项目服务地址无效".to_string())?;
        let client = Client::builder()
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(crate::modules::config::DEFAULT_HTTP_USER_AGENT)
            .build()
            .map_err(|_| "无法连接 WorkBuddy 项目服务".to_string())?;
        // 与服务端约定客户端版本：优先读本机安装的 WorkBuddy 版本，读不到再用
        // 逆向时的基准版本兜底（不要把版本写死在请求里，客户端升级后会失配）。
        let client_version = crate::modules::process::client_version(
            &crate::modules::auth_file::workbuddy_app_path(identity.variant),
        )
        .unwrap_or_else(|| "5.12.3".to_string());
        Ok(Self {
            account,
            identity,
            client,
            origin,
            client_version,
        })
    }

    pub(super) async fn list(&self) -> Result<Vec<ProjectSummary>, String> {
        let mut results = Vec::new();
        for page in 1..=25 {
            let data = self
                .json(
                    Method::GET,
                    None,
                    &[],
                    None,
                    &[("page", page), ("size", 100)],
                )
                .await?;
            let rows = response_items(&data)?;
            let rows: Vec<ProjectSummary> = serde_json::from_value(Value::Array(rows.to_vec()))
                .map_err(|_| "WorkBuddy 返回了无法识别的项目列表".to_string())?;
            for row in &rows {
                validate_project_id(&row.project_id)?;
                if row.name.trim().is_empty()
                    || results
                        .iter()
                        .any(|item: &ProjectSummary| item.project_id == row.project_id)
                {
                    return Err("WorkBuddy 返回了无效或重复的项目".into());
                }
            }
            let count = rows.len();
            results.extend(rows);
            let total = data.get("total").and_then(Value::as_u64);
            if count == 0 || total.map_or(count < 100, |total| results.len() as u64 >= total) {
                return Ok(results);
            }
        }
        Err("WorkBuddy 项目列表超出本次可读取的范围".into())
    }

    pub(super) async fn json(
        &self,
        method: Method,
        id: Option<&str>,
        suffix: &[&str],
        body: Option<Value>,
        query: &[(&str, u32)],
    ) -> Result<Value, String> {
        let url = self.url(id, suffix)?;
        let mut request = self.request(method, url)?.query(query);
        if let Some(body) = body {
            request = request.json(&body);
        }
        parse_response(send(request).await?).await
    }

    pub(super) async fn upload(
        &self,
        id: &str,
        kind: &str,
        form: reqwest::multipart::Form,
    ) -> Result<Value, String> {
        let url = self.url(Some(id), &[kind, "custom"])?;
        let request = self.request(Method::POST, url)?;
        parse_response(send(request.multipart(form)).await?).await
    }

    /// Signed asset links are fetched without WorkBuddy authentication headers.
    pub(super) async fn download(&self, link: &str) -> Result<Vec<u8>, String> {
        let url = Url::parse(link).map_err(|_| "项目资源下载地址无效".to_string())?;
        let host = url.host_str().unwrap_or_default();
        let cloud_asset = [
            ".myqcloud.com",
            ".tencentcos.cn",
            ".tencentcos.com",
            ".workbuddy.cn",
            ".workbuddy.ai",
            ".codebuddy.cn",
            ".codebuddy.ai",
        ]
        .iter()
        .any(|suffix| host.ends_with(suffix));
        if url.scheme() != "https"
            || !cloud_asset
            || url.port_or_known_default() != Some(443)
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err("WorkBuddy 返回了不受支持的项目资源地址".into());
        }
        let response = send(self.client.get(url)).await?;
        if !response.status().is_success() {
            return Err(format!(
                "项目资源下载失败（HTTP {}）",
                response.status().as_u16()
            ));
        }
        let bytes = read_bounded(response, PACKAGE_LIMIT).await?;
        if !bytes.starts_with(b"PK\x03\x04") && !bytes.starts_with(b"\x1f\x8b") {
            return Err("WorkBuddy 返回的项目资源不是有效包格式".into());
        }
        Ok(bytes)
    }

    fn url(&self, id: Option<&str>, suffix: &[&str]) -> Result<Url, String> {
        let mut url = self.origin.clone();
        url.set_path(PROJECT_PATH);
        if let Some(id) = id {
            validate_project_id(id)?;
            url.path_segments_mut()
                .map_err(|_| "WorkBuddy 项目服务地址无效".to_string())?
                .extend(std::iter::once(id).chain(suffix.iter().copied()));
        }
        Ok(url)
    }

    fn request(&self, method: Method, url: Url) -> Result<reqwest::RequestBuilder, String> {
        let mode = if method == Method::GET {
            at_rest::AccessMode::ReadOnly
        } else {
            at_rest::AccessMode::Write
        };
        let usable = at_rest::resolve_or_envelope_error(self.account, mode)?;
        let usable = usable.as_ref().unwrap_or(self.account);
        if account::get_str(usable, "access_token").is_none_or(|text| text.trim().is_empty()) {
            return Err("该账号没有可用的 WorkBuddy 登录凭据，请先重新登录".into());
        }
        let mut request = self.client.request(method, url);
        for (key, value) in account::build_auth_headers(usable) {
            if !key.eq_ignore_ascii_case("content-type") {
                let name = header::HeaderName::from_bytes(key.as_bytes())
                    .map_err(|_| "账号请求头无效".to_string())?;
                let mut value = header::HeaderValue::from_str(&value)
                    .map_err(|_| "账号请求头无效".to_string())?;
                if name == header::AUTHORIZATION {
                    value.set_sensitive(true);
                }
                request = request.header(name, value);
            }
        }
        let language = if self.identity.variant == crate::modules::variant::WbVariant::Cn {
            "zh-CN"
        } else {
            "en-US"
        };
        Ok(request
            .header(header::ACCEPT_LANGUAGE, language)
            .header("X-Client-Version", self.client_version.as_str()))
    }
}

pub(super) fn response_items(value: &Value) -> Result<&[Value], String> {
    value
        .get("items")
        .unwrap_or(value)
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| "WorkBuddy 项目列表的格式无法识别".to_string())
}

pub(super) fn text(data: &Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .filter_map(|key| data.get(key))
        .filter_map(Value::as_str)
        .find(|val| !val.trim().is_empty())
        .map(str::to_string)
}

async fn send(request: reqwest::RequestBuilder) -> Result<Response, String> {
    request.send().await.map_err(|e| {
        if e.is_timeout() {
            "WorkBuddy 项目服务响应超时"
        } else {
            "无法连接 WorkBuddy 项目服务"
        }
        .into()
    })
}

async fn parse_response(response: Response) -> Result<Value, String> {
    let status = response.status();
    if !status.is_success() {
        return Err(match status.as_u16() {
            401 => "WorkBuddy 项目服务要求该账号重新登录".into(),
            403 => "该账号没有访问或编辑项目的权限".into(),
            404 => "WorkBuddy 项目不存在，或当前档位不支持该项目操作".into(),
            409 => "WorkBuddy 项目发生冲突，请刷新预览".into(),
            code => format!("WorkBuddy 项目服务返回 HTTP {code}"),
        });
    }
    let data: Value = serde_json::from_slice(&read_bounded(response, JSON_LIMIT).await?)
        .map_err(|_| "WorkBuddy 项目服务没有返回可识别的数据".to_string())?;
    match data.get("code").and_then(Value::as_i64) {
        Some(0) => Ok(data.get("data").cloned().unwrap_or(Value::Null)),
        Some(code) => Err(format!("WorkBuddy 项目服务拒绝本次操作（代码 {code}）")),
        None => Err("WorkBuddy 项目服务返回格式不受支持".into()),
    }
}

async fn read_bounded(mut response: Response, limit: usize) -> Result<Vec<u8>, String> {
    if response
        .content_length()
        .is_some_and(|len| len > limit as u64)
    {
        return Err("WorkBuddy 项目响应超出大小上限".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "读取 WorkBuddy 项目服务响应时连接中断".to_string())?
    {
        if bytes.len() + chunk.len() > limit {
            return Err("WorkBuddy 项目响应超出大小上限".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn response_items_accepts_array_and_items_object() {
        assert_eq!(response_items(&json!([{"a": 1}])).unwrap().len(), 1);
        assert_eq!(
            response_items(&json!({"items": [{"a": 1}], "total": 1}))
                .unwrap()
                .len(),
            1
        );
        assert!(response_items(&json!({"total": 0})).is_err());
    }

    #[test]
    fn text_skips_empty_and_non_string_values() {
        assert_eq!(
            text(&json!({"a": "", "b": "x"}), &["a", "b"]).as_deref(),
            Some("x")
        );
        assert_eq!(
            text(&json!({"a": 1, "b": "y"}), &["a", "b"]).as_deref(),
            Some("y")
        );
        assert_eq!(text(&json!({"a": null}), &["a"]), None);
    }
}
