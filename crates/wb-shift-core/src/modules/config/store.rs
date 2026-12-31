use super::paths::store_dir;
use super::paths::workbuddy_exe_cache_file;
use crate::modules::variant::WbVariant;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

// ---------------------------------------------------------------------------
// 并发运行标志（替代 Python threading.Lock，Send 安全可跨 await）
// ---------------------------------------------------------------------------

/// RAII 运行标志：进入临界区置 true，Drop 时复位。
pub struct RunFlagGuard<'a> {
    flag: &'a AtomicBool,
}

impl<'a> RunFlagGuard<'a> {
    /// 尝试获取标志；已被占用返回 None。
    pub fn try_acquire(flag: &'a AtomicBool) -> Option<Self> {
        if flag.swap(true, Ordering::SeqCst) {
            None
        } else {
            Some(Self { flag })
        }
    }
}

impl Drop for RunFlagGuard<'_> {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::SeqCst);
    }
}

// ---------------------------------------------------------------------------
// 时间
// ---------------------------------------------------------------------------

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn utc_iso() -> String {
    // 对照 Python utc_iso：%Y-%m-%dT%H-%M-%S + "Z"
    format!("{}Z", chrono::Utc::now().format("%Y-%m-%dT%H-%M-%S"))
}

// ---------------------------------------------------------------------------
// 文件
// ---------------------------------------------------------------------------

/// 原子写文件（临时文件 + rename），对照 Python atomic_write。
pub fn atomic_write(path: &Path, content: &str) -> std::io::Result<()> {
    atomic_write_bytes(path, content.as_bytes())
}

/// 原子写二进制文件（xlsx 等）：与文本版共用临时文件 + rename 策略。
///
/// **内容未变跳过真实写入**（磁盘寿命优化）：入口处先读目标文件逐字节比对，完全一致
/// 就直接返回 `Ok(())`，不再产生 tmp 文件、rename 与 mtime 更新。安全性依据：
/// - 本工具的所有读取方都按**内容**消费（账号库新鲜度校验明确不依赖 mtime，见
///   `auth_file::sync` 文件头），跳过写入对它们字节级等价；
/// - 唯一消费 mtime 的两处都不受影响：`rate_limit_events` 的 mtime 判据针对**第三方**
///   CLI `state.json`（本工具从不写它）；`session_groups::disk_cache` 指纹里的成员正文
///   mtime **保留不变反而受益**——重复写相同内容不再刷新 mtime，缓存不会因此被误判失效；
/// - 事件日志（error_log / credential_events / refresh_audit）每行都带时间戳，内容必然
///   变化，不会落入「跳过」分支，环形重写口径（按行数）不受影响；
/// - 并发写相同内容：各方各自走完整原子写或各自跳过，终态字节一致，与原实现等价。
///
/// 已知行为差异（可接受）：目标文件**只读**且内容一致时，旧实现写 tmp 失败报错，
/// 新实现按「目标已是所需状态」返回 `Ok`；内容不一致时仍走完整写入并照常报错。
pub fn atomic_write_bytes(path: &Path, content: &[u8]) -> std::io::Result<()> {
    // 读失败（不存在 / 权限 / 是目录）一律走完整写入路径，与旧行为一致。
    if let Ok(existing) = std::fs::read(path) {
        if existing.as_slice() == content {
            return Ok(());
        }
    }
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let tmp = path.with_file_name(format!("{file_name}.tmp-{}", uuid::Uuid::new_v4().simple()));
    if let Err(e) = std::fs::write(&tmp, content) {
        eprintln!("[atomic] write tmp FAILED: {e}");
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        eprintln!("[atomic] rename FAILED: {e}");
        // rename 失败时清理临时文件，避免在目标目录残留 `<name>.tmp-*`。
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 时间戳归一化
// ---------------------------------------------------------------------------

/// 把秒/毫秒/字符串时间戳统一为毫秒；无效返回 None。对照 server.py `_norm_ts`。
///
/// **0 / 负数 / 非有限值一律视为「没有这个时间」**（issue #202）：上游把「未设置」写成
/// `0` 的情况真实存在（`refreshExpiresAt: 0`、`expiresAt: 0`），旧实现把 0 乘 1000 后
/// 当成有效时刻返回，于是「本次响应给的有效期」会被一个占位 0 顶掉，账号被判成
/// 早已过期或永不过期——两种都错。负数同理；`NaN` / `inf` 转 `i64` 会静默变 0，
/// 因此必须在转换前挡掉。
pub fn norm_ts(v: Option<&Value>) -> Option<i64> {
    let raw: f64 = match v {
        Some(Value::String(s)) => s.trim().parse::<f64>().ok()?,
        Some(Value::Number(n)) => n.as_f64()?,
        _ => return None,
    };
    if !raw.is_finite() || raw <= 0.0 {
        return None;
    }
    let ts = if raw < 10_000_000_000.0 {
        raw * 1000.0 // 秒 → 毫秒
    } else {
        raw
    };
    // `as i64` 对超大值饱和：这里只可能在脏数据上出现，返回饱和值比 panic 合适。
    Some(ts as i64)
}

/// 旧格式（单 `exe` 字段）解析，CodeBuddy CN 应用缓存沿用该格式。
pub(super) fn parse_workbuddy_exe_cache_json(text: &str) -> Option<PathBuf> {
    let v: Value = serde_json::from_str(text).ok()?;
    let exe = v.get("exe")?.as_str()?.trim();
    if exe.is_empty() {
        None
    } else {
        Some(PathBuf::from(exe))
    }
}

/// 按档位读缓存：新格式按档位分键，旧格式单键仅国内版认。
pub(super) fn parse_workbuddy_exe_cache_json_for(
    text: &str,
    variant: WbVariant,
) -> Option<PathBuf> {
    let v: Value = serde_json::from_str(text).ok()?;
    let keyed = v.get(variant.exe_cache_key());
    let legacy = if variant == WbVariant::Cn {
        v.get("exe")
    } else {
        None
    };
    let exe = keyed.or(legacy)?.as_str()?.trim();
    if exe.is_empty() {
        None
    } else {
        Some(PathBuf::from(exe))
    }
}

/// 读取上次成功解析到的 WorkBuddy 应用路径（按档位分键）；损坏或空文件视为无缓存。
pub fn load_workbuddy_exe_cache(variant: WbVariant) -> Option<PathBuf> {
    let f = workbuddy_exe_cache_file();
    if !f.exists() {
        return None;
    }
    let text = std::fs::read_to_string(&f).ok()?;
    parse_workbuddy_exe_cache_json_for(&text, variant)
}

/// 把某档位的路径并入缓存内容（旧格式单键按国内版迁移，写回新格式）。
pub(super) fn upsert_workbuddy_exe_cache_json(
    text: &str,
    variant: WbVariant,
    exe: &Path,
) -> String {
    let mut root = serde_json::from_str::<Value>(text)
        .ok()
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    if let Some(obj) = root.as_object_mut() {
        if let Some(Value::String(legacy)) = obj.remove("exe") {
            if !legacy.trim().is_empty() {
                obj.entry(WbVariant::Cn.exe_cache_key().to_string())
                    .or_insert(Value::String(legacy));
            }
        }
        obj.insert(
            variant.exe_cache_key().to_string(),
            json!(exe.to_string_lossy()),
        );
    }
    serde_json::to_string_pretty(&root).unwrap_or_default()
}

/// 记住已存在的 WorkBuddy 应用路径（按档位分键；旧格式单键在写回时升级）。
pub fn save_workbuddy_exe_cache(variant: WbVariant, exe: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(store_dir())?;
    let file = workbuddy_exe_cache_file();
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    atomic_write(&file, &upsert_workbuddy_exe_cache_json(&text, variant, exe))
}

/// 清除某档位的缓存项；无其它档位残留则删除文件。
pub fn clear_workbuddy_exe_cache(variant: WbVariant) {
    let file = workbuddy_exe_cache_file();
    let Ok(text) = std::fs::read_to_string(&file) else {
        return;
    };
    let Ok(mut root) = serde_json::from_str::<Value>(&text) else {
        let _ = std::fs::remove_file(&file);
        return;
    };
    let Some(obj) = root.as_object_mut() else {
        let _ = std::fs::remove_file(&file);
        return;
    };
    obj.remove(variant.exe_cache_key());
    if variant == WbVariant::Cn {
        obj.remove("exe");
    }
    if obj.is_empty() {
        let _ = std::fs::remove_file(&file);
        return;
    }
    let content = serde_json::to_string_pretty(&root).unwrap_or_default();
    let _ = atomic_write(&file, &content);
}

pub fn codebuddy_cn_app_cache_file() -> PathBuf {
    store_dir().join("codebuddy_cn_app.json")
}

pub(super) fn parse_codebuddy_cn_app_cache_json(text: &str) -> Option<PathBuf> {
    parse_workbuddy_exe_cache_json(text)
}

/// 读取上次成功解析到的 CodeBuddy CN 应用路径；损坏或空文件视为无缓存。
pub fn load_codebuddy_cn_app_cache() -> Option<PathBuf> {
    let f = codebuddy_cn_app_cache_file();
    if !f.exists() {
        return None;
    }
    let text = std::fs::read_to_string(&f).ok()?;
    parse_codebuddy_cn_app_cache_json(&text)
}

pub fn save_codebuddy_cn_app_cache(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(store_dir())?;
    let content =
        serde_json::to_string_pretty(&json!({ "exe": path.to_string_lossy() })).unwrap_or_default();
    atomic_write(&codebuddy_cn_app_cache_file(), &content)
}

pub fn clear_codebuddy_cn_app_cache() {
    let _ = std::fs::remove_file(codebuddy_cn_app_cache_file());
}

pub fn codebuddy_ide_app_cache_file() -> PathBuf {
    store_dir().join("codebuddy_ide_app.json")
}

fn parse_codebuddy_ide_app_cache_json(text: &str) -> Option<PathBuf> {
    parse_workbuddy_exe_cache_json(text)
}

pub fn load_codebuddy_ide_app_cache() -> Option<PathBuf> {
    let f = codebuddy_ide_app_cache_file();
    if !f.exists() {
        return None;
    }
    let text = std::fs::read_to_string(&f).ok()?;
    parse_codebuddy_ide_app_cache_json(&text)
}

pub fn save_codebuddy_ide_app_cache(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(store_dir())?;
    let content =
        serde_json::to_string_pretty(&json!({ "exe": path.to_string_lossy() })).unwrap_or_default();
    atomic_write(&codebuddy_ide_app_cache_file(), &content)
}

pub fn clear_codebuddy_ide_app_cache() {
    let _ = std::fs::remove_file(codebuddy_ide_app_cache_file());
}

/// 报告里某一类条目的数量（缺字段按 0）。
pub(crate) fn count_items(report: &Value, key: &str) -> usize {
    report
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 测试用临时目录：进程内唯一 tag，测试结束自动清理（不碰用户数据目录）。
    struct TempDir {
        path: std::path::PathBuf,
    }

    impl TempDir {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "wb-shift-store-{tag}-{}-{}",
                std::process::id(),
                now_nanos()
            ));
            std::fs::create_dir_all(&path).expect("创建临时目录");
            Self { path }
        }

        fn join(&self, name: &str) -> std::path::PathBuf {
            self.path.join(name)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn now_nanos() -> u128 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    }

    /// 内容与现有文件完全一致 → 跳过真实写入：不产生 tmp 残留、mtime 保持不变。
    #[test]
    fn atomic_write_skips_when_content_unchanged() {
        let dir = TempDir::new("skip");
        let file = dir.join("cfg.json");
        atomic_write(&file, "{\"a\":1}").expect("首次写入");
        let before = std::fs::metadata(&file)
            .expect("meta")
            .modified()
            .expect("mtime");
        // 等 2ms 再写相同内容：若真的写盘，mtime 至少前进（文件系统时间戳精度 > 1ms）。
        std::thread::sleep(std::time::Duration::from_millis(2));
        atomic_write(&file, "{\"a\":1}").expect("二次写入相同内容");
        let after = std::fs::metadata(&file)
            .expect("meta")
            .modified()
            .expect("mtime");
        assert_eq!(before, after, "内容未变时 mtime 不应被刷新（跳过真实写入）");
        // 无 tmp 残留
        let leftovers: Vec<_> = std::fs::read_dir(&dir.path)
            .expect("readdir")
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "不应残留临时文件");
    }

    /// 内容变化 → 正常写入；目标不存在 → 正常写入；空串 vs 空文件也按未变跳过。
    #[test]
    fn atomic_write_normal_paths_intact() {
        let dir = TempDir::new("normal");
        let file = dir.join("cfg.json");
        // 目标不存在：走完整写入
        atomic_write(&file, "v1").expect("首写");
        assert_eq!(std::fs::read_to_string(&file).expect("read"), "v1");
        // 内容变化：覆盖
        atomic_write(&file, "v2").expect("改写");
        assert_eq!(std::fs::read_to_string(&file).expect("read"), "v2");
        // 相同内容：跳过（不报错）
        atomic_write(&file, "v2").expect("相同内容写");
        assert_eq!(std::fs::read_to_string(&file).expect("read"), "v2");
        // 空文件 + 空内容：未变跳过（不报错）
        let empty = dir.join("empty.bin");
        atomic_write_bytes(&empty, b"").expect("写空内容");
        atomic_write_bytes(&empty, b"").expect("再次写空内容");
        assert_eq!(std::fs::read(&empty).expect("read"), b"");
        // 二进制内容一致跳过、不一致覆盖
        let bin = dir.join("data.bin");
        atomic_write_bytes(&bin, &[0u8, 1, 2, 255]).expect("写二进制");
        atomic_write_bytes(&bin, &[0u8, 1, 2, 255]).expect("相同二进制");
        atomic_write_bytes(&bin, &[0u8, 1, 2, 254]).expect("不同二进制");
        assert_eq!(std::fs::read(&bin).expect("read"), vec![0u8, 1, 2, 254]);
    }
}
