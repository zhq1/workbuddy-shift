//! 本地定制：调用官方客户端自身的「退出登录」入口（不是杀进程、不是关窗口）。
//!
//! 为什么需要：切换产品时用账号库里的副本替换认证文件，客户端会拿着这份凭据短暂登录，
//! 但几分钟后就会被服务端强退。若把这次登录当成成功，Shift 会误判账号已就绪，用户一对话
//! 就被踢下线。因此切换流程在替换凭据并拉起客户端后，必须调用官方客户端的「退出登录」
//! 入口把这份临时登录态真正退出，再由用户亲自发起登录；只有用户自登后凭据刷新才算成功。
//!
//! 实现口径（WorkBuddy 5.13.2 实测，三步缺一不可）：
//! - macOS：`osascript` + System Events 按 bundle id 定位进程，
//!   1) 找左下角账户入口（头像 / 设置）并点击，展开账户菜单；
//!   2) 在菜单里点「退出登录 / 退出账号 / 登出 / Log Out / Sign Out」；
//!   3) 等「确认退出登录？」弹窗出现，点其中的红色「退出登录」按钮。
//!   需要「辅助功能」授权（系统设置 → 隐私与安全性 → 辅助功能 → 勾选 WorkBuddy Shift）；
//!   找不到按钮或授权失败时返回可读错误，绝不静默假装成功。
//! - Windows：PowerShell + UIAutomation 按进程名找窗口，执行同样的三步 Invoke。
//! - 其它平台：明确返回不支持。
//!
//! 不拦「关闭进程」，不改变任何凭据文件；本模块只做 UI 点击，状态迁移由调用方负责。

#[cfg(any(target_os = "macos", target_os = "windows"))]
use crate::modules::process::run_cmd_timeout;
use crate::modules::variant::WbVariant;

/// 退出按钮关键词（中英文，均不含纯「退出」，避免误点「退出应用」）。
const LABEL_KEYWORDS: &[&str] = &["退出登录", "退出账号", "登出", "Log Out", "Sign Out"];

/// macOS 辅助功能授权缺失时的可执行提示。
#[cfg(target_os = "macos")]
const MACOS_ACCESSIBILITY_HINT: &str = "缺少 macOS 辅助功能授权：打开「系统设置 → 隐私与安全性 → 辅助功能」，勾选 WorkBuddy Shift 后重试；也可在官方客户端手动退出登录";

/// 尝试点击官方客户端的「退出登录」按钮（含二次确认）。
///
/// `account_hint` 为当前账号显示名，用于从左下角多个按钮中定位账户入口。
/// 返回实际点击到的按钮文案；失败时返回可读原因（调用方必须提示用户手动退出，不得吞掉）。
pub fn click_client_logout(variant: WbVariant, account_hint: Option<&str>) -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        click_macos(variant, account_hint)
    }
    #[cfg(target_os = "windows")]
    {
        click_windows(variant, account_hint)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (variant, account_hint);
        Err("当前平台不支持自动点击官方客户端退出登录按钮，请在官方客户端手动退出登录".to_string())
    }
}

/// 转义 AppleScript 字符串字面量（只会出现在提示关键词里，仍须防引号注入）。
#[cfg(target_os = "macos")]
fn escape_applescript(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(target_os = "macos")]
fn macos_permission_error(stderr: &str) -> Option<String> {
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("10004")
        || lower.contains("权限违例")
        || lower.contains("not authorized")
        || lower.contains("not allowed")
        || lower.contains("-25211")
        || lower.contains("apidisabled")
    {
        return Some(MACOS_ACCESSIBILITY_HINT.to_string());
    }
    None
}

/// 生成 macOS 三步退出登录 AppleScript（独立出来供语法回归测试）。
#[cfg(target_os = "macos")]
fn macos_logout_script(bundle_id: &str, hint: &str) -> String {
    format!(
        r#"with timeout of 85 seconds
    tell application "System Events"
        set targetProc to first process whose bundle identifier is "{bundle_id}"
        set frontmost of targetProc to true
        delay 0.4
        if (count of windows of targetProc) is 0 then return "ERR:未找到官方客户端窗口"
        set targetWin to item 1 of windows of targetProc
        set winPos to position of targetWin
        set winSize to size of targetWin
        set wx to item 1 of winPos
        set wy to item 2 of winPos
        set ww to item 1 of winSize
        set wh to item 2 of winSize
        set kLogout to {{"退出登录", "退出账号", "登出", "Log Out", "Sign Out"}}
        set kHint to {{"账号", "账户", "设置", "头像", "用户", "account", "profile", "settings", "avatar", "{hint}"}}

        -- 阶段 0：若菜单已经展开，直接点「退出登录」
        set logoutRef to missing value
        set logoutName to ""
        set candidates to (every UI element of entire contents of targetWin whose (role is "AXButton" or role is "AXMenuItem"))
        repeat with el in candidates
            try
                set n to name of el
                if n is missing value then set n to description of el
                if n is not missing value then
                    repeat with k in kLogout
                        if n contains k then
                            set logoutRef to el
                            set logoutName to n
                            exit repeat
                        end if
                    end repeat
                end if
            end try
            if logoutRef is not missing value then exit repeat
        end repeat

        if logoutRef is missing value then
            -- 阶段 1：点左下角账户入口（头像 / 设置）
            set triggerRef to missing value
            set bestScore to -1
            set allButtons to (every UI element of entire contents of targetWin whose role is "AXButton")
            repeat with el in allButtons
                try
                    set p to position of el
                    set bx to item 1 of p
                    set byPos to item 2 of p
                    if bx >= wx - 5 and bx <= wx + 300 and byPos >= wy + wh - 120 and byPos <= wy + wh + 5 then
                        set txt to ""
                        try
                            set n0 to name of el
                            if n0 is not missing value then set txt to n0
                        end try
                        try
                            set d0 to description of el
                            if d0 is not missing value then set txt to txt & " " & d0
                        end try
                        set score to 0
                        repeat with h in kHint
                            if h is not "" and txt contains h then set score to 1
                        end repeat
                        if score > bestScore then
                            set bestScore to score
                            set triggerRef to el
                        end if
                    end if
                end try
            end repeat
            if triggerRef is missing value then return "ERR:未找到左下角账户入口（头像/设置）"
            click triggerRef

            -- 阶段 2：轮询账户菜单里的「退出登录」
            repeat 12 times
                delay 0.3
                set candidates to (every UI element of entire contents of targetWin whose (role is "AXButton" or role is "AXMenuItem"))
                repeat with el in candidates
                    try
                        set n to name of el
                        if n is missing value then set n to description of el
                        if n is not missing value then
                            repeat with k in kLogout
                                if n contains k then
                                    set logoutRef to el
                                    set logoutName to n
                                    exit repeat
                                end if
                            end repeat
                        end if
                    end try
                    if logoutRef is not missing value then exit repeat
                end repeat
                if logoutRef is not missing value then exit repeat
            end repeat
            if logoutRef is missing value then return "ERR:展开账户菜单后未找到「退出登录」"
        end if

        click logoutRef

        -- 阶段 3：等「确认退出登录？」弹窗并点红色「退出登录」
        set confirmRef to missing value
        repeat 12 times
            delay 0.35
            set dialogTexts to (every UI element of entire contents of targetWin whose role is "AXStaticText")
            set hasConfirm to false
            repeat with t in dialogTexts
                try
                    set v to value of t
                    if v is not missing value then
                        if v contains "确认退出登录" or v contains "确认登出" or v contains "Confirm Log Out" or v contains "Log out of" then
                            set hasConfirm to true
                            exit repeat
                        end if
                    end if
                end try
            end repeat
            if hasConfirm then
                set confirmButtons to (every UI element of entire contents of targetWin whose role is "AXButton")
                repeat with el in confirmButtons
                    try
                        set n to name of el
                        if n is missing value then set n to description of el
                        if n is not missing value then
                            repeat with k in kLogout
                                if n contains k then
                                    set confirmRef to el
                                    exit repeat
                                end if
                            end repeat
                        end if
                    end try
                    if confirmRef is not missing value then exit repeat
                end repeat
                if confirmRef is not missing value then exit repeat
            end if
        end repeat
        if confirmRef is missing value then return "ERR:未找到「确认退出登录」弹窗中的退出登录按钮"
        click confirmRef
        return logoutName & "（已确认）"
    end tell
end timeout
"#,
        bundle_id = bundle_id,
        hint = hint
    )
}

#[cfg(target_os = "macos")]
fn click_macos(variant: WbVariant, account_hint: Option<&str>) -> Result<String, String> {
    let script = macos_logout_script(
        variant.macos_bundle_id(),
        &escape_applescript(account_hint.unwrap_or("")),
    );
    let output = run_cmd_timeout("osascript", &["-e", script.as_str()], 90)
        .ok_or_else(|| "调用官方客户端退出按钮超时（需系统辅助功能授权）".to_string())?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if let Some(hint) = macos_permission_error(&stderr) {
            return Err(hint);
        }
        return Err(format!(
            "调用官方客户端退出按钮失败（请检查系统辅助功能授权，或在客户端手动退出登录）：{}",
            if stderr.is_empty() {
                "未知错误"
            } else {
                &stderr
            }
        ));
    }
    if let Some(reason) = stdout.strip_prefix("ERR:") {
        return Err(format!(
            "自动退出登录未完成：{reason}；请在官方客户端左下角点击账户头像 →「退出登录」→ 确认退出"
        ));
    }
    if stdout.is_empty() {
        return Err("未在官方客户端界面找到「退出登录」按钮，请在客户端手动退出登录".to_string());
    }
    Ok(stdout)
}

#[cfg(target_os = "windows")]
fn escape_powershell(text: &str) -> String {
    text.replace('\'', "''")
}

#[cfg(target_os = "windows")]
fn click_windows(variant: WbVariant, account_hint: Option<&str>) -> Result<String, String> {
    let image_names: Vec<&str> = variant.windows_process_image_names().to_vec();
    let names_json = serde_json::to_string(&image_names).unwrap_or_else(|_| "[]".to_string());
    let hint = escape_powershell(account_hint.unwrap_or(""));
    let ps = format!(
        r#"
Add-Type -AssemblyName UIAutomationClient
$names = ConvertFrom-Json '{names_json}'
$hint = '{hint}'
$keywords = @('退出登录','退出账号','登出','Log Out','Sign Out')
$hintWords = @('账号','账户','设置','头像','用户','account','profile','settings','avatar',$hint)
$root = [System.Windows.Automation.AutomationElement]::RootElement
$procs = Get-Process | Where-Object {{ $names -contains $_.ProcessName }}
if (-not $procs) {{ Write-Output 'ERR:未找到官方客户端进程'; exit 0 }}
$pids = @($procs | ForEach-Object {{ $_.Id }})
$all = @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition))
$owned = @($all | Where-Object {{ $pids -contains $_.Current.ProcessId }})
if ($owned.Count -eq 0) {{ Write-Output 'ERR:未找到官方客户端窗口'; exit 0 }}

function Invoke-Element($el) {{
    $inv = $el.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
    if ($inv) {{ $inv.Invoke(); return $true }}
    $sel = $el.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern)
    if ($sel) {{ $sel.Select(); return $true }}
    return $false
}}
function Find-ByKeywords($pool, $words) {{
    foreach ($el in $pool) {{
        $n = $el.Current.Name
        if (-not $n) {{ continue }}
        foreach ($k in $words) {{
            if ($k -and $n.Contains($k)) {{ return $el }}
        }}
    }}
    return $null
}}

# 阶段 0：菜单已展开时直接点退出登录
$logout = Find-ByKeywords $owned $keywords
if (-not $logout) {{
    # 阶段 1：找左下角账户入口（取窗口内 y 最大、x 最小的候选按钮）
    $buttons = @($owned | Where-Object {{ $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Button' }})
    $minY = ($buttons | ForEach-Object {{ $_.Current.BoundingRectangle.Bottom }} | Measure-Object -Maximum).Maximum
    $bottom = @($buttons | Where-Object {{ $_.Current.BoundingRectangle.Bottom -ge ($minY - 120) }})
    $trigger = $null
    $bestScore = -1
    foreach ($el in $bottom) {{
        $text = ($el.Current.Name + ' ' + $el.Current.AutomationId).ToLowerInvariant()
        $score = 0
        foreach ($h in $hintWords) {{
            if ($h -and $text.Contains($h.ToLowerInvariant())) {{ $score = 1 }}
        }}
        if ($score -gt $bestScore) {{ $bestScore = $score; $trigger = $el }}
    }}
    if (-not $trigger) {{ Write-Output 'ERR:未找到左下角账户入口（头像/设置）'; exit 0 }}
    if (-not (Invoke-Element $trigger)) {{ Write-Output 'ERR:账户入口无法点击'; exit 0 }}

    # 阶段 2：轮询菜单
    for ($i = 0; $i -lt 12; $i++) {{
        Start-Sleep -Milliseconds 300
        $owned = @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition) | Where-Object {{ $pids -contains $_.Current.ProcessId }})
        $logout = Find-ByKeywords $owned $keywords
        if ($logout) {{ break }}
    }}
    if (-not $logout) {{ Write-Output 'ERR:展开账户菜单后未找到「退出登录」'; exit 0 }}
}}
$hit = $logout.Current.Name
if (-not (Invoke-Element $logout)) {{ Write-Output 'ERR:退出登录菜单项无法点击'; exit 0 }}

# 阶段 3：等「确认退出登录？」弹窗并点红色按钮
$confirmed = $false
for ($i = 0; $i -lt 12; $i++) {{
    Start-Sleep -Milliseconds 350
    $owned = @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition) | Where-Object {{ $pids -contains $_.Current.ProcessId }})
    $hasDialog = @($owned | Where-Object {{ $_.Current.Name -and ($_.Current.Name.Contains('确认退出登录') -or $_.Current.Name.Contains('Confirm Log Out')) }}).Count -gt 0
    if (-not $hasDialog) {{ continue }}
    $confirmBtn = Find-ByKeywords (@($owned | Where-Object {{ $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Button' }})) $keywords
    if ($confirmBtn -and (Invoke-Element $confirmBtn)) {{ $confirmed = $true; break }}
}}
if (-not $confirmed) {{ Write-Output 'ERR:未找到「确认退出登录」弹窗中的退出登录按钮'; exit 0 }}
Write-Output ($hit + '（已确认）')
"#,
        names_json = names_json,
        hint = hint
    );
    let mut args: Vec<String> = vec![
        "-NoProfile".into(),
        "-NonInteractive".into(),
        "-Command".into(),
    ];
    args.push(ps);
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = run_cmd_timeout("powershell", &arg_refs, 90)
        .ok_or_else(|| "调用官方客户端退出按钮超时".to_string())?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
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
    if let Some(reason) = stdout.strip_prefix("ERR:") {
        return Err(format!(
            "自动退出登录未完成：{reason}；请在官方客户端左下角点击账户头像 →「退出登录」→ 确认退出"
        ));
    }
    if stdout.is_empty() {
        return Err("未在官方客户端界面找到「退出登录」按钮，请在客户端手动退出登录".to_string());
    }
    Ok(stdout)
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

    #[cfg(target_os = "macos")]
    #[test]
    fn permission_error_maps_to_accessibility_guidance() {
        let hint = macos_permission_error(
            "execution error: “System Events”遇到一个错误：发生权限违例。 (-10004)",
        )
        .expect("应识别辅助功能授权错误");
        assert!(hint.contains("辅助功能"));
        assert!(hint.contains("WorkBuddy Shift"));
        assert!(macos_permission_error("some other error").is_none());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn applescript_hint_escapes_quotes() {
        assert_eq!(escape_applescript("a\"b\\c"), "a\\\"b\\\\c");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn applescript_parses_without_syntax_error() {
        // 用不存在的 bundle id 让脚本停在「找不到进程」而不是真正点击 UI；
        // 目的是把 AppleScript 保留字（如 by）等语法错误挡在 CI 之前。
        let script = macos_logout_script("com.example.nonexistent.client", "zhq");
        let output = std::process::Command::new("osascript")
            .arg("-e")
            .arg(&script)
            .output()
            .expect("osascript 应存在");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !stderr.contains("syntax error") && !stderr.contains("语法错误") && !stderr.contains("-2741"),
            "AppleScript 语法错误：{stderr}"
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn powershell_hint_escapes_single_quotes() {
        assert_eq!(escape_powershell("o'neil"), "o''neil");
    }
}
