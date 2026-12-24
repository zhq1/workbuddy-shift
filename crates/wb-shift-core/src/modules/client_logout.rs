//! 本地定制：调用官方客户端自身的「退出登录」入口（不是杀进程、不是关窗口）。
//!
//! 为什么需要：切换产品时用账号库里的副本替换认证文件，客户端会拿着这份凭据短暂登录，
//! 但几分钟后就会被服务端强退。若把这次登录当成成功，Shift 会误判账号已就绪，用户一对话
//! 就被踢下线。因此切换流程在替换凭据并拉起客户端后，必须调用官方客户端的「退出登录」
//! 入口把这份临时登录态真正退出，再由用户亲自发起登录；只有用户自登后凭据刷新才算成功。
//!
//! 实现口径（WorkBuddy 5.13.2 实测，三步缺一不可）：
//! 1. 点左下角账户入口（AX 角色为 `AXPopUpButton`，名称含账号名；不是 AXButton）；
//! 2. 点弹出菜单最后一行「退出登录」（菜单未暴露到 AX 树，用入口相对坐标）；
//! 3. 等「确认退出登录？」弹窗，按红色按钮像素质心点击（弹窗文本/按钮同样未暴露到 AX 树）。
//!
//! macOS 用内联 Swift（ApplicationServices + CGEvent + CoreGraphics，零临时文件）实现；
//! 需要「辅助功能」授权（系统设置 → 隐私与安全性 → 辅助功能 → 勾选 WorkBuddy Shift）。
//! 找不到按钮或授权失败时返回可读错误，绝不静默假装成功。
//!
//! Windows：PowerShell + UIAutomation 按进程名找窗口，执行同样的三步 Invoke。
//! 其它平台：明确返回不支持。
//!
//! 不拦「关闭进程」，不改变任何凭据文件；本模块只做 UI 点击，状态迁移由调用方负责。

#[cfg(target_os = "windows")]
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
pub fn click_client_logout(
    variant: WbVariant,
    account_hint: Option<&str>,
) -> Result<String, String> {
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

#[cfg(target_os = "macos")]
fn macos_permission_error(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    if lower.contains("10004")
        || lower.contains("权限违例")
        || lower.contains("not authorized")
        || lower.contains("not allowed")
        || lower.contains("assistive access")
        || lower.contains("-1719")
        || lower.contains("-25211")
        || lower.contains("apidisabled")
    {
        return Some(MACOS_ACCESSIBILITY_HINT.to_string());
    }
    None
}

/// 内联 Swift 脚本：经 stdin 交给 `swift -`，不在磁盘落任何临时文件。
#[cfg(target_os = "macos")]
fn macos_swift_script() -> &'static str {
    r#"import ApplicationServices
import AppKit
import CoreGraphics
import Darwin
import Foundation

func attr(_ el: AXUIElement, _ name: String) -> AnyObject? {
    var v: AnyObject?
    guard AXUIElementCopyAttributeValue(el, name as CFString, &v) == .success else { return nil }
    return v
}
func str(_ el: AXUIElement, _ name: String) -> String { (attr(el, name) as? String) ?? "" }
func click(_ x: CGFloat, _ y: CGFloat) {
    let p = CGPoint(x: x, y: y)
    CGEvent(mouseEventSource: nil, mouseType: .leftMouseDown, mouseCursorPosition: p, mouseButton: .left)?.post(tap: .cghidEventTap)
    usleep(80_000)
    CGEvent(mouseEventSource: nil, mouseType: .leftMouseUp, mouseCursorPosition: p, mouseButton: .left)?.post(tap: .cghidEventTap)
}
func esc() {
    CGEvent(keyboardEventSource: nil, virtualKey: 53, keyDown: true)?.post(tap: .cghidEventTap)
    CGEvent(keyboardEventSource: nil, virtualKey: 53, keyDown: false)?.post(tap: .cghidEventTap)
}
func redButton(in rect: CGRect) -> (CGFloat, CGFloat, Int)? {
    // CGDisplayCreateImage 在 macOS 15 SDK 被标为 obsoleted（Swift 直接调用无法通过编译），
    // 运行期经 dlsym 取符号，保留相同像素定位行为并兼容 Xcode 16.4+ 的 macOS 15 SDK。
    typealias CreateImageFn = @convention(c) (CGDirectDisplayID) -> CGImage?
    guard let sym = dlsym(nil, "CGDisplayCreateImage") else { return nil }
    let createImage = unsafeBitCast(sym, to: CreateImageFn.self)
    guard let cg = createImage(CGMainDisplayID()) else { return nil }
    let ptr = CFDataGetBytePtr(cg.dataProvider!.data)!, bpr = cg.bytesPerRow
    var sx = 0.0, sy = 0.0, n = 0
    for y in max(0, Int(rect.minY))..<min(cg.height, Int(rect.maxY)) {
        let row = ptr + y * bpr
        for x in max(0, Int(rect.minX))..<min(cg.width, Int(rect.maxX)) {
            let p = row + x * 4
            // CGDisplayCreateImage 像素序 BGRA
            let r = Int(p[2]), g = Int(p[1]), b = Int(p[0])
            if r > 210 && g < 130 && b < 130 && r - g > 90 && r - b > 90 {
                sx += CGFloat(x); sy += CGFloat(y); n += 1
            }
        }
    }
    return n > 500 ? (sx / CGFloat(n), sy / CGFloat(n), n) : nil
}
func findTrigger(_ el: AXUIElement, _ hint: String, _ depth: Int = 0) -> AXUIElement? {
    if depth > 16 { return nil }
    let role = str(el, kAXRoleAttribute)
    let title = str(el, kAXTitleAttribute)
    let desc = str(el, kAXDescriptionAttribute)
    if role == "AXPopUpButton" &&
        ((!hint.isEmpty && (title.contains(hint) || desc.contains(hint))) ||
         title.contains("账号") || title.contains("账户")) {
        return el
    }
    if let kids = attr(el, kAXChildrenAttribute) as? [AXUIElement] {
        for k in kids { if let hit = findTrigger(k, hint, depth + 1) { return hit } }
    }
    return nil
}

let bundleId = CommandLine.arguments[1]
let hint = CommandLine.arguments[2]
guard let proc = NSWorkspace.shared.runningApplications.first(where: { $0.bundleIdentifier == bundleId }) else {
    print("ERR:官方客户端未运行"); exit(0)
}
proc.activate(options: [])
usleep(350_000)
let axApp = AXUIElementCreateApplication(proc.processIdentifier)
_ = AXUIElementSetAttributeValue(axApp, "AXEnhancedUserInterface" as CFString, true as CFTypeRef)
usleep(300_000)
let wins = attr(axApp, kAXWindowsAttribute) as? [AXUIElement] ?? []
guard let win = wins.first else { print("ERR:未找到官方客户端窗口"); exit(0) }
var wp = CGPoint.zero, ws = CGSize.zero
if let v = attr(win, kAXPositionAttribute) { AXValueGetValue(v as! AXValue, .cgPoint, &wp) }
if let v = attr(win, kAXSizeAttribute) { AXValueGetValue(v as! AXValue, .cgSize, &ws) }
guard ws.width > 400 && ws.height > 300 else { print("ERR:官方客户端窗口尺寸异常"); exit(0) }

// 清掉可能残留的菜单，确保后续点击从确定的初始态开始
esc()
usleep(250_000)

// 1) 左下角账户入口：AXPopUpButton（5.13.2 实测名称形如 "zhq zhq"），失败则用窗口相对坐标兜底
var tx = wp.x + 99, ty = wp.y + ws.height - 28
if let t = findTrigger(axApp, hint),
   let pv = attr(t, kAXPositionAttribute), let sv = attr(t, kAXSizeAttribute) {
    var p = CGPoint.zero, s = CGSize.zero
    AXValueGetValue(pv as! AXValue, .cgPoint, &p)
    AXValueGetValue(sv as! AXValue, .cgSize, &s)
    if p.x >= wp.x - 5 && p.x <= wp.x + 300 && p.y >= wp.y + ws.height - 120 && p.y <= wp.y + ws.height + 5 {
        tx = p.x + s.width / 2; ty = p.y + s.height / 2
    }
}
click(tx, ty)
usleep(1_100_000)

// 2) 账户菜单最后一行「退出登录」（菜单未暴露到 AX 树，用入口中心相对偏移）
click(tx - 38, ty - 61)
usleep(1_100_000)

// 3) 「确认退出登录？」弹窗中的红色按钮：像素质心定位，不依赖按钮文案
let search = CGRect(x: wp.x + ws.width * 0.35, y: wp.y + ws.height * 0.3,
                    width: ws.width * 0.5, height: ws.height * 0.45)
guard let red = redButton(in: search) else {
    esc()
    print("ERR:未找到「确认退出登录」弹窗中的红色退出登录按钮")
    exit(0)
}
click(red.0, red.1)
usleep(400_000)
print("OK:退出登录（已确认）")
"#
}

/// 经 stdin 执行 Swift 脚本并回收输出（含超时）。
#[cfg(target_os = "macos")]
fn run_swift_stdin(script: &str, args: &[&str], timeout_secs: u64) -> Option<std::process::Output> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let mut child = Command::new("swift")
        .arg("-")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    if let Some(mut stdin) = child.stdin.take() {
        // 写入失败说明 swift 已退出，交由后续 try_wait 读取错误输出。
        let _ = stdin.write_all(script.as_bytes());
    }
    let mut stdout = child.stdout.take()?;
    let mut stderr = child.stderr.take()?;
    let out_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = std::io::Read::read_to_end(&mut stdout, &mut buf);
        buf
    });
    let err_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = std::io::Read::read_to_end(&mut stderr, &mut buf);
        buf
    });
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    while child.try_wait().ok().flatten().is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let status = child.wait().ok()?;
    Some(std::process::Output {
        status,
        stdout: out_reader.join().unwrap_or_default(),
        stderr: err_reader.join().unwrap_or_default(),
    })
}

#[cfg(target_os = "macos")]
fn click_macos(variant: WbVariant, account_hint: Option<&str>) -> Result<String, String> {
    let bundle_id = variant.macos_bundle_id();
    let hint = account_hint.unwrap_or("");
    let output = run_swift_stdin(macos_swift_script(), &[bundle_id, hint], 120)
        .ok_or_else(|| "调用官方客户端退出按钮超时（需系统辅助功能授权）".to_string())?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if let Some(h) = macos_permission_error(&stderr) {
            return Err(h);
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
    if let Some(label) = stdout.strip_prefix("OK:") {
        return Ok(label.to_string());
    }
    Err("未在官方客户端界面找到「退出登录」按钮，请在客户端手动退出登录".to_string())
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
    fn swift_script_contains_three_steps_and_trigger_role() {
        let script = macos_swift_script();
        assert!(script.contains("AXPopUpButton"));
        assert!(script.contains("AXEnhancedUserInterface"));
        assert!(script.contains("CGDisplayCreateImage"));
        assert!(script.contains("ERR:未找到「确认退出登录」弹窗中的红色退出登录按钮"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn swift_script_compiles() {
        let output = run_swift_stdin(
            macos_swift_script(),
            &["com.example.nonexistent.client", "zhq"],
            120,
        )
        .expect("swift 应可用");
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stdout.starts_with("ERR:官方客户端未运行"),
            "stderr={stderr}"
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn powershell_hint_escapes_single_quotes() {
        assert_eq!(escape_powershell("o'neil"), "o''neil");
    }
}
