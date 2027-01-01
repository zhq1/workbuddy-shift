//! 本地定制：切换产品/账号时的客户端启动与退出重登行为（设置页可切换）。
//!
//! 配置文件 `client_launch_config.json` 含三个字段：
//! - `no_launch`：默认 `false`（恢复作者原逻辑：关闭 → 刷新状态 → 启动客户端）；
//!   设为 `true` 时仅刷新状态、不自动拉起官方客户端。仅对 `logout_on_switch=false`
//!   （保留原版逻辑）生效；两种退出重登档必须打开客户端让用户手动登录，不受此开关限制。
//! - `logout_on_switch`：默认 `true`（切换前先关老客户端、同步会话后退出重登）；
//!   设为 `false` 恢复上游原版「切走留快照、切回免重登」行为。
//! - `relogin_mode`：默认 `"reclaim_clear"`（强退老客户端后取回老账户 live 明文凭据到 Shift，
//!   同步两账户会话后吊销新账户凭据——官方认证文件清空 + `.logged-out`，账号库副本只读供查
//!   积分，再打开客户端让用户手动登录）；`"kill_clear"` 为同样清退新账户凭据但老账户记
//!   `Revoked`（不取回）；`"click_logout"` 为同步会话后写入新账户凭据并启动客户端、等稳定后
//!   自动点击官方「退出登录」按钮并确认（需 macOS 辅助功能授权 / Windows UIAutomation）。
//!   仅在 `logout_on_switch=true` 时生效。
//! - `allow_revoked_switch`：默认 `true`（凭据被吊销也能切换账户并同步数据）；设为 `false`
//!   恢复原行为——目标账号凭据已吊销（owner=`revoked`）时切号前置闸直接拒绝。
//!   开启时只放行「切换 + 会话/设置/定时任务同步」：被吊销的凭据**绝不写回官方认证文件、
//!   绝不被拿去续期**，切过去后清退官方凭据并写 `.logged-out`，客户端停在登录页等用户
//!   重新登录；目标账号的 `revoked` 所有权状态保持粘性不变。
//! - `allow_revoked_readonly_query`：默认 `true`（凭据被吊销也能只读查询面板数据）。
//!   吊销的只是 refresh token，access token 在服务端往往仍有效（签到/积分查询可成功）。
//!   开启时前端账号卡对吊销账号照常发起并展示**只读查询**结果：积分余额、套餐周期
//!   重置时间、官方请求用量明细（每模型统计）；token 轮换仍被刷新闸门阻断，「立即续期」
//!   仍按吊销拒绝。关闭后吊销账号回到「只显示需重新登录、不查询」的旧行为。
//!   模型限流恢复时间（429 台账）来自客户端/CLI/IDE 本地事件，与本开关无关。
//!
//! 该文件仅本机、不进设置包导出。读取失败时各字段独立回退默认值，绝不因为配置损坏
//! 而意外禁止打开客户端或意外保留旧登录态。

use super::*;
use crate::modules::config::paths::client_launch_config_file;

/// 退出重登方式（设置页下拉框的选项值）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReloginMode {
    /// 默认档：强退老客户端 → 取回老账户 live 明文凭据到 Shift → 同步会话后吊销新账户凭据
    /// （账号库副本只读可查积分）→ 打开客户端让用户手动登录。
    ReclaimAndClear,
    /// 强退老客户端并吊销老账户凭据 → 同步会话后吊销新账户凭据 → 打开客户端手动登录。
    KillAndClear,
    /// 同步完成后替入凭据并启动客户端 → 等稳定后自动点击官方「退出登录」→ 确认弹窗。
    ClickLogout,
}

impl ReloginMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReclaimAndClear => "reclaim_clear",
            Self::KillAndClear => "kill_clear",
            Self::ClickLogout => "click_logout",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "reclaim_clear" => Some(Self::ReclaimAndClear),
            "kill_clear" => Some(Self::KillAndClear),
            "click_logout" => Some(Self::ClickLogout),
            _ => None,
        }
    }
}

pub const DEFAULT_RELOGIN_MODE: ReloginMode = ReloginMode::ReclaimAndClear;

/// 默认：恢复作者自动打开客户端；切换时强退并清除凭据后重开，等待用户手动登录。
pub fn default_client_launch_config() -> Value {
    json!({
        "no_launch": false,
        "logout_on_switch": true,
        "relogin_mode": DEFAULT_RELOGIN_MODE.as_str(),
        "allow_revoked_switch": true,
        "allow_revoked_readonly_query": true,
    })
}

/// 从默认路径读取配置。
pub fn load_client_launch_config() -> Value {
    load_client_launch_config_at(&client_launch_config_file())
}

/// 可注入路径的读取（单测隔离用）。
pub(crate) fn load_client_launch_config_at(path: &Path) -> Value {
    let input = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok());
    resolve_client_launch_config(input.as_ref())
}

/// 纯函数解析：显式值覆盖默认；每个字段独立回退，非法 `relogin_mode` 回退默认。
pub(crate) fn resolve_client_launch_config(input: Option<&Value>) -> Value {
    let mut cfg = default_client_launch_config();
    let map = input.and_then(Value::as_object);
    if let Some(no_launch) = map
        .and_then(|map| map.get("no_launch"))
        .and_then(Value::as_bool)
    {
        cfg["no_launch"] = json!(no_launch);
    }
    if let Some(logout) = map
        .and_then(|map| map.get("logout_on_switch"))
        .and_then(Value::as_bool)
    {
        cfg["logout_on_switch"] = json!(logout);
    }
    if let Some(mode) = map
        .and_then(|map| map.get("relogin_mode"))
        .and_then(Value::as_str)
        .and_then(ReloginMode::parse)
    {
        cfg["relogin_mode"] = json!(mode.as_str());
    }
    if let Some(allow_revoked) = map
        .and_then(|map| map.get("allow_revoked_switch"))
        .and_then(Value::as_bool)
    {
        cfg["allow_revoked_switch"] = json!(allow_revoked);
    }
    if let Some(allow_readonly) = map
        .and_then(|map| map.get("allow_revoked_readonly_query"))
        .and_then(Value::as_bool)
    {
        cfg["allow_revoked_readonly_query"] = json!(allow_readonly);
    }
    cfg
}

/// 保存配置（只保留已知字段，原子写）。
pub fn save_client_launch_config(cfg: &Value) -> std::io::Result<()> {
    let mut merged = default_client_launch_config();
    if let Some(no_launch) = cfg.get("no_launch").and_then(Value::as_bool) {
        merged["no_launch"] = json!(no_launch);
    }
    if let Some(logout) = cfg.get("logout_on_switch").and_then(Value::as_bool) {
        merged["logout_on_switch"] = json!(logout);
    }
    if let Some(mode) = cfg
        .get("relogin_mode")
        .and_then(Value::as_str)
        .and_then(ReloginMode::parse)
    {
        merged["relogin_mode"] = json!(mode.as_str());
    }
    if let Some(allow_revoked) = cfg.get("allow_revoked_switch").and_then(Value::as_bool) {
        merged["allow_revoked_switch"] = json!(allow_revoked);
    }
    if let Some(allow_readonly) = cfg
        .get("allow_revoked_readonly_query")
        .and_then(Value::as_bool)
    {
        merged["allow_revoked_readonly_query"] = json!(allow_readonly);
    }
    std::fs::create_dir_all(store_dir())?;
    let content = serde_json::to_string_pretty(&merged).unwrap_or_default();
    atomic_write(&client_launch_config_file(), &content)
}

/// 读取当前 `no_launch` 布尔值（供开关模块同步读取）。
pub fn no_launch_enabled() -> bool {
    load_client_launch_config()
        .get("no_launch")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// 读取当前 `logout_on_switch` 布尔值（供切换流程同步读取）。
pub fn logout_on_switch_enabled() -> bool {
    load_client_launch_config()
        .get("logout_on_switch")
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

/// 读取当前退出重登方式（默认 `reclaim_clear`）。
pub fn relogin_mode() -> ReloginMode {
    load_client_launch_config()
        .get("relogin_mode")
        .and_then(Value::as_str)
        .and_then(ReloginMode::parse)
        .unwrap_or(DEFAULT_RELOGIN_MODE)
}

/// 读取「凭据被吊销也能切换账户并同步数据」开关（默认 `true`）。
///
/// 仅供切号执行层读取；与刷新闸门无关——被吊销账号的自动/手动续期一律保持阻断，
/// 不会因为本开关被放行。
pub fn allow_revoked_switch_enabled() -> bool {
    load_client_launch_config()
        .get("allow_revoked_switch")
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

/// 读取「凭据被吊销也能只读查询面板数据」开关（默认 `true`）。
///
/// 只影响前端是否对吊销账号发起并展示只读查询（积分 / 官方用量明细）；
/// 刷新闸门与续期路径不受影响。
pub fn allow_revoked_readonly_query_enabled() -> bool {
    load_client_launch_config()
        .get("allow_revoked_readonly_query")
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_config_defaults_to_launch_and_reclaim_clear() {
        let cfg = resolve_client_launch_config(None);
        assert_eq!(cfg["no_launch"], json!(false));
        assert_eq!(cfg["logout_on_switch"], json!(true));
        assert_eq!(cfg["relogin_mode"], json!("reclaim_clear"));
        assert_eq!(relogin_mode_from(&cfg), ReloginMode::ReclaimAndClear);
    }

    #[test]
    fn legacy_config_without_relogin_mode_defaults_to_reclaim_clear() {
        let cfg = resolve_client_launch_config(Some(&json!({
            "no_launch": false,
            "logout_on_switch": true
        })));
        assert_eq!(cfg["relogin_mode"], json!("reclaim_clear"));
    }

    #[test]
    fn explicit_true_blocks_launch() {
        let cfg = resolve_client_launch_config(Some(&json!({ "no_launch": true })));
        assert_eq!(cfg["no_launch"], json!(true));
        assert_eq!(cfg["logout_on_switch"], json!(true));
        assert_eq!(cfg["relogin_mode"], json!("reclaim_clear"));
    }

    #[test]
    fn malformed_value_falls_back_to_default() {
        let cfg = resolve_client_launch_config(Some(&json!({
            "no_launch": "true",
            "relogin_mode": "invalid"
        })));
        assert_eq!(cfg["no_launch"], json!(false));
        assert_eq!(cfg["logout_on_switch"], json!(true));
        assert_eq!(cfg["relogin_mode"], json!("reclaim_clear"));
    }

    #[test]
    fn logout_on_switch_roundtrip_and_independent_fields() {
        let cfg = resolve_client_launch_config(Some(&json!({
            "no_launch": true,
            "logout_on_switch": false,
            "relogin_mode": "click_logout"
        })));
        assert_eq!(cfg["no_launch"], json!(true));
        assert_eq!(cfg["logout_on_switch"], json!(false));
        assert_eq!(cfg["relogin_mode"], json!("click_logout"));
        assert_eq!(relogin_mode_from(&cfg), ReloginMode::ClickLogout);
        let malformed = resolve_client_launch_config(Some(&json!({
            "no_launch": false,
            "logout_on_switch": "false"
        })));
        assert_eq!(malformed["logout_on_switch"], json!(true));
    }

    #[test]
    fn relogin_mode_roundtrip() {
        for mode in [
            ReloginMode::ReclaimAndClear,
            ReloginMode::KillAndClear,
            ReloginMode::ClickLogout,
        ] {
            assert_eq!(ReloginMode::parse(mode.as_str()), Some(mode));
        }
        assert_eq!(ReloginMode::parse("off"), None);
        assert_eq!(ReloginMode::parse(""), None);
    }

    /// 新开关 `allow_revoked_switch`：缺省/非法值回退 true，显式 false 保留，且不影响其余字段。
    #[test]
    fn allow_revoked_switch_defaults_true_and_roundtrip() {
        // 缺省（旧配置文件没有该字段）→ true
        let cfg = resolve_client_launch_config(None);
        assert_eq!(cfg["allow_revoked_switch"], json!(true));
        let legacy = resolve_client_launch_config(Some(&json!({
            "no_launch": false,
            "logout_on_switch": true,
            "relogin_mode": "reclaim_clear"
        })));
        assert_eq!(legacy["allow_revoked_switch"], json!(true));
        // 显式 false 保留
        let disabled = resolve_client_launch_config(Some(&json!({
            "allow_revoked_switch": false,
            "logout_on_switch": true,
            "relogin_mode": "click_logout"
        })));
        assert_eq!(disabled["allow_revoked_switch"], json!(false));
        assert_eq!(disabled["logout_on_switch"], json!(true));
        assert_eq!(disabled["relogin_mode"], json!("click_logout"));
        // 非法类型回退 true
        let malformed = resolve_client_launch_config(Some(&json!({
            "allow_revoked_switch": "false"
        })));
        assert_eq!(malformed["allow_revoked_switch"], json!(true));
        // 字段独立性：只改 allow_revoked_switch 不动其余字段
        assert_eq!(disabled["no_launch"], json!(false));
    }

    /// 新开关 `allow_revoked_readonly_query`：缺省/非法值回退 true，显式 false 保留，
    /// 与 `allow_revoked_switch` 相互独立。
    #[test]
    fn allow_revoked_readonly_query_defaults_true_and_independent() {
        let cfg = resolve_client_launch_config(None);
        assert_eq!(cfg["allow_revoked_readonly_query"], json!(true));
        let disabled = resolve_client_launch_config(Some(&json!({
            "allow_revoked_readonly_query": false,
            "allow_revoked_switch": true,
            "relogin_mode": "reclaim_clear"
        })));
        assert_eq!(disabled["allow_revoked_readonly_query"], json!(false));
        assert_eq!(disabled["allow_revoked_switch"], json!(true));
        assert_eq!(disabled["relogin_mode"], json!("reclaim_clear"));
        let malformed = resolve_client_launch_config(Some(&json!({
            "allow_revoked_readonly_query": 1
        })));
        assert_eq!(malformed["allow_revoked_readonly_query"], json!(true));
        let malformed_switch = resolve_client_launch_config(Some(&json!({
            "allow_revoked_switch": 0
        })));
        assert_eq!(malformed_switch["allow_revoked_switch"], json!(true));
    }

    fn relogin_mode_from(cfg: &Value) -> ReloginMode {
        cfg.get("relogin_mode")
            .and_then(Value::as_str)
            .and_then(ReloginMode::parse)
            .unwrap_or(DEFAULT_RELOGIN_MODE)
    }
}
