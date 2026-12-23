//! 本地定制：调用官方客户端自身的「退出登录」按钮（不是杀进程、不是关窗口）。
//!
//! 为什么需要：切换产品时用账号库里的副本替换认证文件，客户端会拿着这份凭据短暂登录，
//! 但几分钟后就会被服务端强退。若把这次登录当成成功，Shift 会误判账号已就绪，用户一对话
//! 就被踢下线。因此切换流程在替换凭据并拉起客户端后，必须调用官方客户端的「退出登录」
//! 入口把这份临时登录态真正退出，再由用户亲自发起登录；只有用户自登后凭据刷新才算成功。
//!
//! 实现口径：
//! - macOS：`osascript` + System Events 按 bundle id 定位进程，在菜单栏/窗口 AX 树中查找
//!   名称含「退出登录 / 退出账号 / 登出 / Log Out / Sign Out」的按钮或菜单项并点击。
//!   需要「辅助功能」授权；找不到按钮时返回可读错误，绝不静默假装成功。
//! - Windows：PowerShell + UIAutomation 按进程名找窗口，查找同名 Button / MenuItem 并 Invoke。
//! - 其它平台：明确返回不支持。
//!
//! 不拦「关闭进程」，不改变任何凭据文件；本模块只做 UI 点击，状态迁移由调用方负责。

#[cfg(any(target_os = "macos", target_os = "windows"))]
use crate::modules::process::run_cmd_timeout;
use crate::modules::variant::WbVariant;

/// 退出按钮关键词（中英文，均不含纯「退出」，避免误点「退出应用」）。
const LABEL_KEYWORDS: &[&str] = &["退出登录", "退出账号", "登出", "Log Out", "Sign Out"];

/// 尝试点击官方客户端的「退出登录」按钮。
///
/// 返回实际点击到的按钮文案；失败时返回可读原因（调用方必须提示用户手动退出，不得吞掉）。
pub fn click_client_logout(variant: WbVariant) -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        click_macos(variant)
    }
    #[cfg(target_os = "windows")]
    {
        click_windows(variant)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = variant;
        Err("当前平台不支持自动点击官方客户端退出登录按钮，请在官方客户端手动退出登录".to_string())
    }
}

#[cfg(target_os = "macos")]
fn click_macos(variant: WbVariant) -> Result<String, String> {
    let bundle_id = variant.macos_bundle_id();
    let script = format!(
        r#"with timeout of 20 seconds
    tell application "System Events"
        set targetProc to first process whose bundle identifier is "{bundle_id}"
        set candidates to (every UI element of entire contents of targetProc whose (role is "AXButton" or role is "AXMenuItem") and name is not missing value)
        repeat with el in candidates
            set n to name of el
            if n contains "退出登录" or n contains "退出账号" or n contains "登出" or n contains "Log Out" or n contains "Sign Out" then
                click el
                return n
            end if
        end repeat
    end tell
end timeout
return "" "#,
        bundle_id = bundle_id
    );
    let output = run_cmd_timeout("osascript", &["-e", script.as_str()], 25)
        .ok_or_else(|| "调用官方客户端退出按钮超时（需系统辅助功能授权）".to_string())?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(format!(
            "调用官方客户端退出按钮失败（请检查系统辅助功能授权，或在客户端手动退出登录）：{}",
            if stderr.is_empty() {
                "未知错误"
            } else {
                &stderr
            }
        ));
    }
    let clicked = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if clicked.is_empty() {
        return Err("未在官方客户端界面找到「退出登录」按钮，请在客户端手动退出登录".to_string());
    }
    Ok(clicked)
}

#[cfg(target_os = "windows")]
fn click_windows(variant: WbVariant) -> Result<String, String> {
    let image_names: Vec<&str> = variant.windows_process_image_names().to_vec();
    let names_json = serde_json::to_string(&image_names).unwrap_or_else(|_| "[]".to_string());
    let ps = format!(
        r#"
Add-Type -AssemblyName UIAutomationClient
$names = ConvertFrom-Json '{names_json}'
$keywords = @('退出登录','退出账号','登出','Log Out','Sign Out')
$root = [System.Windows.Automation.AutomationElement]::RootElement
$procs = Get-Process | Where-Object {{ $names -contains $_.ProcessName }}
if (-not $procs) {{ Write-Output ''; exit 0 }}
$pids = @($procs | ForEach-Object {{ $_.Id }})
$all = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
foreach ($el in $all) {{
    if ($pids -notcontains $el.Current.ProcessId) {{ continue }}
    $n = $el.Current.Name
    if (-not $n) {{ continue }}
    foreach ($k in $keywords) {{
        if ($n.Contains($k)) {{
            $inv = $el.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
            if ($inv) {{ $inv.Invoke(); Write-Output $n; exit 0 }}
            $sel = $el.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern)
            if ($sel) {{ $sel.Select(); Write-Output $n; exit 0 }}
        }}
    }}
}}
Write-Output ''
"#,
        names_json = names_json
    );
    let mut args: Vec<String> = vec![
        "-NoProfile".into(),
        "-NonInteractive".into(),
        "-Command".into(),
    ];
    args.push(ps);
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = run_cmd_timeout("powershell", &arg_refs, 25)
        .ok_or_else(|| "调用官方客户端退出按钮超时".to_string())?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(format!(
            "调用官方客户端退出按钮失败，请在客户端手动退出登录：{}",
            if stderr.is_empty() {
                "未知错误"
            } else {
                &stderr
            }
        ));
    }
    let clicked = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if clicked.is_empty() {
        return Err("未在官方客户端界面找到「退出登录」按钮，请在客户端手动退出登录".to_string());
    }
    Ok(clicked)
}

/// 关键词表供单测断言：两份平台实现与文档使用同一口径。
pub fn logout_label_keywords() -> &'static [&'static str] {
    LABEL_KEYWORDS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keywords_cover_both_languages_and_exclude_plain_quit() {
        let joined = logout_label_keywords().join("|");
        for word in ["退出登录", "退出账号", "登出", "Log Out", "Sign Out"] {
            assert!(joined.contains(word));
        }
        assert!(!logout_label_keywords().contains(&"退出"));
    }

    #[test]
    fn macos_bundle_id_available_for_supported_variants() {
        for variant in WbVariant::ALL {
            assert!(!variant.macos_bundle_id().is_empty());
        }
    }
}
