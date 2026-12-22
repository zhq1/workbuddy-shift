//! 本地定制：切换产品/账号时是否禁止启动客户端（设置页可切换）。
//!
//! 配置文件 `client_launch_config.json` 只含一个布尔字段 `no_launch`：
//! - 默认 `true`（本地编译版行为：关闭 → 写凭据 → 不启动）；
//! - 设为 `false` 恢复作者原逻辑（关闭 → 写凭据 → 启动）。
//!
//! 该文件仅本机、不进设置包导出。读取失败时回退默认 true，绝不因为配置损坏
//! 而意外启动客户端。

use super::*;
use crate::modules::config::paths::client_launch_config_file;

/// 默认：禁止启动客户端。
pub fn default_client_launch_config() -> Value {
    json!({ "no_launch": true })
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

/// 纯函数解析：显式布尔值覆盖默认 true。
pub(crate) fn resolve_client_launch_config(input: Option<&Value>) -> Value {
    let mut cfg = default_client_launch_config();
    if let Some(no_launch) = input
        .and_then(Value::as_object)
        .and_then(|map| map.get("no_launch"))
        .and_then(Value::as_bool)
    {
        cfg["no_launch"] = json!(no_launch);
    }
    cfg
}

/// 保存配置（只保留已知字段，原子写）。
pub fn save_client_launch_config(cfg: &Value) -> std::io::Result<()> {
    let mut merged = default_client_launch_config();
    if let Some(no_launch) = cfg.get("no_launch").and_then(Value::as_bool) {
        merged["no_launch"] = json!(no_launch);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_config_defaults_to_no_launch() {
        let cfg = resolve_client_launch_config(None);
        assert_eq!(cfg["no_launch"], json!(true));
    }

    #[test]
    fn explicit_false_restores_launch() {
        let cfg = resolve_client_launch_config(Some(&json!({ "no_launch": false })));
        assert_eq!(cfg["no_launch"], json!(false));
    }

    #[test]
    fn malformed_value_falls_back_to_default() {
        let cfg = resolve_client_launch_config(Some(&json!({ "no_launch": "false" })));
        assert_eq!(cfg["no_launch"], json!(true));
    }
}
