//! 客户端启动控制开关（本地编译版定制）。
//!
//! 需求：切换产品 / 账号时，只把对应账户交给官方客户端（写凭据 / 认证文件），
//! **不调用启动对应客户端的指令**；官方客户端已在运行时仍按原有流程关闭 → 写凭据，
//! 但写完后不再拉起。其余业务逻辑（会话复制 / 同步、设置同步、自动化任务、
//! 凭据所有权交接）逐字不变。
//!
//! 实现口径：只拦「启动 / 重启」，不拦「关闭」。关闭是写凭据的前置条件，
//! 尤其 IDE / VS Code 在「运行中 + restart=false」会直接报错拒绝写入，
//! 因此不能把 restart 整体置 false。
//!
//! 开关来源（优先级从高到低）：
//! 1. `set_no_launch` 进程内覆盖（仅测试 / 内嵌宿主使用）；
//! 2. 环境变量 `WB_SHIFT_NO_CLIENT_LAUNCH`（1/true 或 0/false）；
//! 3. 配置文件 `client_launch_config.json` 的 `no_launch`（默认 false，恢复作者自动打开逻辑）。
//!
//! 桌面设置页写第 3 级；保存后立即生效（每次判定都重读配置，无缓存陈旧问题）。

use std::sync::atomic::{AtomicI8, Ordering};

/// 控制环境变量名。
pub const NO_LAUNCH_ENV: &str = "WB_SHIFT_NO_CLIENT_LAUNCH";

/// 进程内覆盖：-1 = 未覆盖，0 = 允许启动，1 = 禁止启动。
static OVERRIDE: AtomicI8 = AtomicI8::new(-1);

/// 进程内覆盖开关。设置为 true 后所有 launch 入口直接返回成功。
pub fn set_no_launch(value: bool) {
    OVERRIDE.store(if value { 1 } else { 0 }, Ordering::Relaxed);
}

/// 清除进程内覆盖，回到「环境变量 / 配置文件」判定。
pub fn clear_no_launch() {
    OVERRIDE.store(-1, Ordering::Relaxed);
}

/// 当前是否禁止启动客户端。
pub fn no_launch() -> bool {
    match OVERRIDE.load(Ordering::Relaxed) {
        1 => return true,
        0 => return false,
        _ => {}
    }
    if let Ok(value) = std::env::var(NO_LAUNCH_ENV) {
        if value == "1" || value.eq_ignore_ascii_case("true") {
            return true;
        }
        if value == "0" || value.eq_ignore_ascii_case("false") {
            return false;
        }
    }
    crate::modules::config::no_launch_enabled()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_process_switch_blocks_launch() {
        set_no_launch(true);
        assert!(no_launch());
        set_no_launch(false);
        assert!(!no_launch());
        clear_no_launch();
    }

    /// 环境变量覆盖必须能让所有 launch 入口跳过启动。
    #[test]
    fn env_switch_blocks_launch() {
        clear_no_launch();
        std::env::set_var(NO_LAUNCH_ENV, "1");
        assert!(no_launch());
        std::env::set_var(NO_LAUNCH_ENV, "0");
        assert!(!no_launch());
        std::env::remove_var(NO_LAUNCH_ENV);
    }

    /// 进程内覆盖优先级高于环境变量。
    #[test]
    fn in_process_override_beats_env() {
        std::env::set_var(NO_LAUNCH_ENV, "1");
        set_no_launch(false);
        assert!(!no_launch());
        clear_no_launch();
        std::env::remove_var(NO_LAUNCH_ENV);
    }
}
