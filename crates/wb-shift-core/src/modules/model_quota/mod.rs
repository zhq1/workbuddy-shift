//! 官方模型免费额度 / 限流进度（只读查询）。
//!
//! 数据来源：WorkBuddy 客户端模型选择器里「免费额度 · X 后重置 · 剩余 N%」的同源接口：
//! `POST {api}/v2/chat/rate-limit/progress`，请求体 `{"models": ["…"]}`（1–20 个/批），
//! 响应 `{"code":0,"data":{"models":[{"model","status","percent","reset_at"}]}}`
//! （秒级 `reset_at`；`percent` 是**已用百分比**；`status` ∈ normal / exhausted /
//! pending_auth / authorized）。
//!
//! 只使用账号**当前 access token** 做只读请求：绝不调用刷新接口，绝不调用
//! `/v2/chat/rate-limit/authorize`（那是用户主动授权动作）。因此 refresh token 已被吊销
//! （`needsRelogin` / `owner=revoked`）但 access token 仍在有效期内的账号也能查询——
//! 与签到、积分余额查询同一条边界。
//!
//! 候选模型 ID：优先读 WorkBuddy 客户端缓存的账户产品配置
//! （`<data_root>/cache/acc-product-config-v3-*.json` 的
//! `productFeaturesConfig.ModelRateLimitCap.lines[].freeId`），读不到时回退内置清单；
//! 接口只返回其中确实开通了免费额度进度的模型，未知 ID 被忽略，不会误报。

use crate::modules::account;
use crate::modules::config;
use crate::modules::variant::WbVariant;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// 官方免费额度进度接口路径（与客户端 `fetchFreeQuotaProgress` 同源）。
pub const PROGRESS_PATH: &str = "/v2/chat/rate-limit/progress";

/// 单次请求最多模型数（接口约束：1–20）。
const BATCH_SIZE: usize = 20;

/// 单账号成功结果缓存时长（与前端 2 分钟刷新一次对齐：每账号约 2 分钟 1 次官方请求）；
/// 失败结果只短暂缓存，避免每轮界面刷新都重打失败账号。
const CACHE_TTL_OK_MS: i64 = 120_000;
const CACHE_TTL_ERR_MS: i64 = 20_000;

/// 单次调用最多查询的账号数（前端按 20 个一批分片调用）。
const MAX_ACCOUNTS_PER_CALL: usize = 20;

/// 单次调用内并发查询官方接口的账号数上限（小并发：缩短等待，又不给官方接口压力）。
const FETCH_CONCURRENCY: usize = 4;

/// 内置候选模型（客户端缓存读不到时的回退；接口会忽略未开通免费额度的 ID）。
const STATIC_MODELS: &[&str] = &[
    "hy4.1-flash",
    "deepseek-v4.1-flash",
    "glm-5.3-flash",
    "kimi-k3.2-flash",
    "minimax-m4",
    "hy4.1flashctrl",
    "hy4flash-exp",
];

const KNOWN_STATUS: [&str; 4] = ["normal", "exhausted", "pending_auth", "authorized"];

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// 候选模型
// ---------------------------------------------------------------------------

/// 从账户产品配置（JSON）里提取免费额度模型 ID：`ModelRateLimitCap.lines[].freeId`。
fn extract_free_ids(config_json: &Value) -> Vec<String> {
    let Some(lines) = config_json
        .get("productFeaturesConfig")
        .and_then(|v| v.get("ModelRateLimitCap"))
        .and_then(|v| v.get("lines"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in lines {
        let Some(id) = line.get("freeId").and_then(Value::as_str).map(str::trim) else {
            continue;
        };
        if !id.is_empty() && !out.iter().any(|existing| existing == id) {
            out.push(id.to_string());
        }
    }
    out
}

/// 读取客户端缓存的账户产品配置里的免费额度模型 ID（只读、失败静默）。
fn cached_free_ids(data_root: &Path) -> Vec<String> {
    let cache_dir = data_root.join("cache");
    let Ok(entries) = std::fs::read_dir(&cache_dir) else {
        return Vec::new();
    };
    let mut files: Vec<(i64, std::path::PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.starts_with("acc-product-config-v3-") || !name.ends_with(".json") {
                return None;
            }
            let meta = entry.metadata().ok()?;
            if meta.len() > 4 * 1024 * 1024 {
                return None;
            }
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            Some((mtime, entry.path()))
        })
        .collect();
    files.sort_by_key(|item| std::cmp::Reverse(item.0));
    for (_, path) in files.into_iter().take(5) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let ids = extract_free_ids(&value);
        if !ids.is_empty() {
            return ids;
        }
    }
    Vec::new()
}

/// 合并缓存模型与内置回退：去重并保持稳定顺序（缓存优先）。
fn merge_candidates(cached: Vec<String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for id in cached
        .iter()
        .map(String::as_str)
        .chain(STATIC_MODELS.iter().copied())
    {
        let id = id.trim();
        if id.is_empty() || !seen.insert(id.to_string()) {
            continue;
        }
        out.push(id.to_string());
        if out.len() >= BATCH_SIZE * 2 {
            break;
        }
    }
    out
}

/// 候选模型清单：客户端缓存里的免费额度模型 + 内置回退。
pub fn candidate_models(variant: WbVariant) -> Vec<String> {
    merge_candidates(cached_free_ids(&variant.data_root()))
}

// ---------------------------------------------------------------------------
// 解析与规范化
// ---------------------------------------------------------------------------

/// 规范化单个模型条目；缺 `model` 的丢弃。`percent` 截到 0–100 并取整。
fn normalize_entry(raw: &Value) -> Option<Value> {
    let model = raw.get("model")?.as_str()?.trim();
    if model.is_empty() {
        return None;
    }
    let status_raw = raw
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("normal");
    let status = if KNOWN_STATUS.contains(&status_raw) {
        status_raw
    } else {
        "normal"
    };
    let percent_raw = raw.get("percent").and_then(Value::as_f64).unwrap_or(0.0);
    let percent = percent_raw.clamp(0.0, 100.0).floor() as i64;
    let reset_sec = raw.get("reset_at").and_then(Value::as_f64).unwrap_or(0.0);
    let reset_at = if reset_sec.is_finite() && reset_sec > 0.0 {
        Some((reset_sec * 1000.0).round() as i64)
    } else {
        None
    };
    let remaining_percent = if status == "normal" {
        (100 - percent).max(0)
    } else {
        0
    };
    // 「用完」只按剩余 0% 判定（用户口径）：剩余 >0（如已用 70% 剩 30%）不算用完。
    let limited = remaining_percent <= 0;
    Some(json!({
        "model": model,
        "status": status,
        "percent": percent,
        "remainingPercent": remaining_percent,
        "resetAt": reset_at,
        "limited": limited,
    }))
}

/// 解析进度接口响应；`code != 0` 或形状不符都返回可读错误。
fn parse_progress_response(body: &str) -> Result<Vec<Value>, String> {
    let value: Value =
        serde_json::from_str(body).map_err(|_| "模型额度接口返回非 JSON 响应".to_string())?;
    let code = value.get("code").and_then(Value::as_i64).unwrap_or(-1);
    if code != 0 {
        let msg = value
            .get("msg")
            .and_then(Value::as_str)
            .unwrap_or("未知错误");
        return Err(format!(
            "模型额度接口返回错误（code={code}）：{}",
            msg.chars().take(120).collect::<String>()
        ));
    }
    let models = value
        .get("data")
        .and_then(|d| d.get("models"))
        .and_then(Value::as_array)
        .ok_or_else(|| "模型额度接口响应缺少 data.models".to_string())?;
    Ok(models.iter().filter_map(normalize_entry).collect())
}

// ---------------------------------------------------------------------------
// HTTP 只读查询
// ---------------------------------------------------------------------------

fn progress_headers(account: &Value, origin: &str) -> HashMap<String, String> {
    let mut headers = account::build_auth_headers(account);
    headers.insert("X-Client-Platform".to_string(), "web".to_string());
    headers.insert(
        "Accept".to_string(),
        "application/json, text/plain, */*".to_string(),
    );
    headers.insert("Origin".to_string(), origin.to_string());
    headers.insert("Referer".to_string(), format!("{origin}/"));
    headers
}

/// 按 `models` 分批查询（每批 ≤20），返回规范化条目。`base_url` 可注入（单测用本地桩）。
async fn fetch_progress_with_models(
    account: &Value,
    base_url: &str,
    models: &[String],
) -> Result<Vec<Value>, String> {
    let token = account
        .get("access_token")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if token.is_empty() {
        return Err("账号没有可用的 access token".to_string());
    }
    if models.is_empty() {
        return Ok(Vec::new());
    }
    let url = format!("{base_url}{PROGRESS_PATH}");
    let origin = base_url.trim_end_matches('/');
    let headers = progress_headers(account, origin);
    let mut out: Vec<Value> = Vec::new();
    let mut seen = BTreeSet::new();
    for chunk in models.chunks(BATCH_SIZE) {
        let (status, _resp_headers, text) = config::http_request_raw(
            &url,
            "POST",
            Some(json!({ "models": chunk })),
            Some(&headers),
            None,
            true,
        )
        .await;
        if status == 0 {
            return Err(format!(
                "请求模型额度失败：{}",
                text.chars().take(160).collect::<String>()
            ));
        }
        if status == 401 || status == 403 {
            return Err(format!("访问令牌不可用（HTTP {status}），需重新登录"));
        }
        if !(200..300).contains(&status) {
            let snippet: String = text.chars().take(160).collect();
            return Err(format!("模型额度接口 HTTP {status}：{snippet}"));
        }
        for entry in parse_progress_response(&text)? {
            if let Some(model) = entry.get("model").and_then(Value::as_str) {
                if seen.insert(model.to_string()) {
                    out.push(entry);
                }
            }
        }
    }
    out.sort_by(|a, b| {
        a.get("model")
            .and_then(Value::as_str)
            .cmp(&b.get("model").and_then(Value::as_str))
    });
    Ok(out)
}

/// 查询单个账号的模型免费额度/限流进度（只读，不刷新令牌）。
pub async fn fetch_account_progress(account: &Value) -> Result<Vec<Value>, String> {
    let variant = WbVariant::from_account(account);
    let models = candidate_models(variant);
    fetch_progress_with_models(account, variant.api_endpoint(), &models).await
}

// ---------------------------------------------------------------------------
// 聚合入口（带短 TTL 缓存）
// ---------------------------------------------------------------------------

struct CacheEntry {
    at: i64,
    ok: bool,
    models: Vec<Value>,
    error: String,
}

fn cache() -> &'static Mutex<HashMap<String, CacheEntry>> {
    static CACHE: OnceLock<Mutex<HashMap<String, CacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 查询指定账号的模型额度进度（带 120s 成功缓存 / 20s 失败缓存，最多 4 并发）。
///
/// 返回形状：`{ "accounts": [ { "accountId", "ok": true, "fetchedAt", "models": [...] } |
/// { "accountId", "ok": false, "error": "…" } ] }`。只读、不刷新凭据、不自动授权。
/// 入参顺序保持不变；空/重复 id 会被忽略。
pub async fn get_model_quota_progress(account_ids: &[String]) -> Value {
    let accounts = account::load_accounts();
    let now = now_ms();
    let mut ids: Vec<String> = Vec::new();
    let mut seen = BTreeSet::new();
    for id in account_ids
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        if seen.insert(id.to_string()) {
            ids.push(id.to_string());
        }
        if ids.len() >= MAX_ACCOUNTS_PER_CALL {
            break;
        }
    }
    let mut results: HashMap<String, Value> = HashMap::new();
    let mut to_fetch: Vec<(String, Value)> = Vec::new();
    for id in &ids {
        let Some(acc) = accounts
            .iter()
            .find(|a| a.get("id").and_then(Value::as_str) == Some(id.as_str()))
        else {
            results.insert(
                id.clone(),
                json!({ "accountId": id, "ok": false, "error": "账号不存在" }),
            );
            continue;
        };
        // 可重建缓存：中毒时取回旧值继续（下一次请求会整体刷新）；见 locks 模块约定。
        let cached = {
            let guard = crate::modules::locks::recover(cache());
            guard.get(id).and_then(|entry| {
                let ttl = if entry.ok {
                    CACHE_TTL_OK_MS
                } else {
                    CACHE_TTL_ERR_MS
                };
                (now - entry.at < ttl).then(|| {
                    build_result(
                        id,
                        entry.ok,
                        entry.at,
                        entry.models.clone(),
                        entry.error.clone(),
                    )
                })
            })
        };
        if let Some(hit) = cached {
            results.insert(id.clone(), hit);
        } else {
            to_fetch.push((id.clone(), acc.clone()));
        }
    }

    for chunk in to_fetch.chunks(FETCH_CONCURRENCY) {
        let mut set = tokio::task::JoinSet::new();
        for (id, acc) in chunk.iter().cloned() {
            set.spawn(async move {
                let fetched = fetch_account_progress(&acc).await;
                (id, fetched)
            });
        }
        while let Some(joined) = set.join_next().await {
            match joined {
                Ok((id, Ok(models))) => {
                    {
                        let mut guard = crate::modules::locks::recover(cache());
                        guard.insert(
                            id.clone(),
                            CacheEntry {
                                at: now,
                                ok: true,
                                models: models.clone(),
                                error: String::new(),
                            },
                        );
                    }
                    results.insert(
                        id.clone(),
                        build_result(&id, true, now, models, String::new()),
                    );
                }
                Ok((id, Err(error))) => {
                    {
                        let mut guard = crate::modules::locks::recover(cache());
                        guard.insert(
                            id.clone(),
                            CacheEntry {
                                at: now,
                                ok: false,
                                models: Vec::new(),
                                error: error.clone(),
                            },
                        );
                    }
                    results.insert(id.clone(), build_result(&id, false, now, Vec::new(), error));
                }
                Err(_) => {
                    // 单个查询任务异常退出：对应 id 会在下面按缺失兜底成错误项。
                }
            }
        }
    }

    let accounts_out: Vec<Value> = ids
        .iter()
        .map(|id| {
            results.remove(id).unwrap_or_else(
                || json!({ "accountId": id, "ok": false, "error": "查询任务异常中断" }),
            )
        })
        .collect();
    json!({ "accounts": accounts_out })
}

fn build_result(id: &str, ok: bool, fetched_at: i64, models: Vec<Value>, error: String) -> Value {
    if ok {
        json!({
            "accountId": id,
            "ok": true,
            "fetchedAt": fetched_at,
            "models": models,
        })
    } else {
        json!({ "accountId": id, "ok": false, "error": error })
    }
}

#[cfg(test)]
mod tests;
