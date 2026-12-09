//! 续期 / 凭据相关失败映射。

use super::super::{Entry, FailureSeverity};

pub(crate) fn entries() -> &'static [Entry] {
    &[Entry {
        code: "SHIFT-CREDENTIAL-REVOKED",
        severity: FailureSeverity::Blocking,
        needles: &[
            "凭据已吊销",
            "refresh token revoked",
            "invalid_grant",
            "needs_relogin",
        ],
        hint: Some("从官方客户端接回账号或重新完成 OAuth 授权；账号卡 → 重新授权"),
    }]
}
