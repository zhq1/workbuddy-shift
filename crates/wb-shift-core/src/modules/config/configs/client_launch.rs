//! 本地定制：切换产品/账号时的客户端启动与退出重登行为（设置页可切换）。
//!
//! 配置文件 `client_launch_config.json` 含两个布尔字段：
//! - `no_launch`：默认 `false`（恢复作者原逻辑：关闭 → 刷新状态 → 启动客户端）；
//!   设为 `true` 时仅刷新状态、不自动拉起官方客户端。
//! - `logout_on_switch`：默认 `true`（切换前真正退出旧账户、刷新 Shift 状态，
//!   同时作废新账户凭据，客户端打开即登录页；是否打开受 `no_launch` 约束）；
//!   设为 `false` 恢复既有「切走留快照、切回免重登」行为。
//!
//! 该文件仅本机、不进设置包导出。读取失败时分别回退默认 false / true，绝不因为配置损坏
//! 而意外禁止打开客户端或意外保留旧登录态。

use super::*;
use crate::modules::config::paths::client_launch_config_file;

/// 默认：恢复作者自动打开客户端；切换时退出旧账户并等待重新登录。
pub fn default_client_launch_config() -> Value {
    json!({ "no_launch": false, "logout_on_switch": true })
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

/// 纯函数解析：显式布尔值覆盖默认；每个字段独立回退。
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_config_defaults_to_launch_and_relogin() {
        let cfg = resolve_client_launch_config(None);
        assert_eq!(cfg["no_launch"], json!(false));
        assert_eq!(cfg["logout_on_switch"], json!(true));
    }

    #[test]
    fn explicit_true_blocks_launch() {
        let cfg = resolve_client_launch_config(Some(&json!({ "no_launch": true })));
        assert_eq!(cfg["no_launch"], json!(true));
        assert_eq!(cfg["logout_on_switch"], json!(true));
    }

    #[test]
    fn malformed_value_falls_back_to_default() {
        let cfg = resolve_client_launch_config(Some(&json!({ "no_launch": "true" })));
        assert_eq!(cfg["no_launch"], json!(false));
        assert_eq!(cfg["logout_on_switch"], json!(true));
    }

    #[test]
    fn logout_on_switch_roundtrip_and_independent_fields() {
        let cfg = resolve_client_launch_config(Some(&json!({
            "no_launch": true,
            "logout_on_switch": false
        })));
        assert_eq!(cfg["no_launch"], json!(true));
        assert_eq!(cfg["logout_on_switch"], json!(false));
        let malformed = resolve_client_launch_config(Some(&json!({
            "no_launch": false,
            "logout_on_switch": "false"
        })));
        assert_eq!(malformed["logout_on_switch"], json!(true));
    }
}
