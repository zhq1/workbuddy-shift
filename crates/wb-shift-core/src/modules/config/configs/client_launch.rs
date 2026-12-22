//! 本地定制：切换产品/账号时是否禁止启动客户端（设置页可切换）。
//!
//! 配置文件 `client_launch_config.json` 含两个布尔字段：
//! - `no_launch`：默认 `true`（本地编译版行为：关闭 → 写凭据 → 不启动）；
//!   设为 `false` 恢复作者原逻辑（关闭 → 写凭据 → 启动）。
//! - `logout_on_switch`：默认 `false`（保持既有「切走留快照、切回免重登」行为）；
//!   设为 `true` 时，切换前先写官方 `.logged-out` 退出标记并作废旧账户登录态快照，
//!   再交割新账户凭据（写回会清标记，后续流程不变）。
//!
//! 该文件仅本机、不进设置包导出。读取失败时分别回退默认 true / false，绝不因为配置损坏
//! 而意外启动客户端或意外退出旧账户。

use super::*;
use crate::modules::config::paths::client_launch_config_file;

/// 默认：禁止启动客户端；不主动退出旧账户。
pub fn default_client_launch_config() -> Value {
    json!({ "no_launch": true, "logout_on_switch": false })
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
        .unwrap_or(true)
}

/// 读取当前 `logout_on_switch` 布尔值（供切换流程同步读取）。
pub fn logout_on_switch_enabled() -> bool {
    load_client_launch_config()
        .get("logout_on_switch")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_config_defaults_to_no_launch() {
        let cfg = resolve_client_launch_config(None);
        assert_eq!(cfg["no_launch"], json!(true));
        assert_eq!(cfg["logout_on_switch"], json!(false));
    }

    #[test]
    fn explicit_false_restores_launch() {
        let cfg = resolve_client_launch_config(Some(&json!({ "no_launch": false })));
        assert_eq!(cfg["no_launch"], json!(false));
        assert_eq!(cfg["logout_on_switch"], json!(false));
    }

    #[test]
    fn malformed_value_falls_back_to_default() {
        let cfg = resolve_client_launch_config(Some(&json!({ "no_launch": "false" })));
        assert_eq!(cfg["no_launch"], json!(true));
        assert_eq!(cfg["logout_on_switch"], json!(false));
    }

    #[test]
    fn logout_on_switch_roundtrip_and_independent_fields() {
        let cfg = resolve_client_launch_config(Some(&json!({
            "no_launch": false,
            "logout_on_switch": true
        })));
        assert_eq!(cfg["no_launch"], json!(false));
        assert_eq!(cfg["logout_on_switch"], json!(true));
        let malformed = resolve_client_launch_config(Some(&json!({
            "no_launch": true,
            "logout_on_switch": "true"
        })));
        assert_eq!(malformed["logout_on_switch"], json!(false));
    }
}
