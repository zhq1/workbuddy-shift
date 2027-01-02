import type {
  ModelQuotaProgressEntry,
  ModelQuotaProgressPayload,
  RateLimitEntry,
} from "@/lib/types";

/** 官方额度刷新间隔：每账号每 2 分钟最多一次网络查询（后端同样按 120s 缓存）。 */
export const QUOTA_REFRESH_INTERVAL_MS = 120_000;

/**
 * 官方免费额度进度 → 限流条目（纯函数）。
 *
 * 只把「剩余 0% 且恢复时刻仍在未来」的模型转成 `RateLimitEntry`：
 * - 用完只按剩余百分比 0% 判定；剩余 >0（如已用 70% 剩 30%）只展示百分比，不算限流；
 * - `resetAt` 缺失或已过期（窗口已重置）不展示，避免显示「限额至 00:00」这类过期标记；
 * - `source` 固定 `quota-api`（卡片 tooltip 显示「来自官方额度」）；`remainingPercent` 随条目带出。
 */
function entriesFromModels(
  models: ModelQuotaProgressEntry[] | undefined,
  fetchedAt: number,
  now: number,
): RateLimitEntry[] {
  const entries: RateLimitEntry[] = [];
  for (const model of models ?? []) {
    // 「用完」只按剩余 0% 判定（用户口径）：剩余 >0（如已用 70% 剩 30%）只是显示百分比，不算限流。
    if (model.remainingPercent > 0) continue;
    if (typeof model.resetAt !== "number" || model.resetAt <= now) continue;
    entries.push({
      model: model.model,
      resetAt: model.resetAt,
      firstSeenAt: fetchedAt,
      hitCount: 1,
      source: "quota-api",
      remainingPercent: model.remainingPercent,
    });
  }
  return entries;
}

/** 官方额度进度（按账号聚合的 models）→ 限额条目（只留剩余 0% 且 resetAt 未过期的模型）。 */
export function limitedEntriesFromQuotaMap(
  quotaByAccount: Record<string, ModelQuotaProgressEntry[]>,
  now: number,
): Record<string, RateLimitEntry[]> {
  const out: Record<string, RateLimitEntry[]> = {};
  for (const [accountId, models] of Object.entries(quotaByAccount)) {
    const entries = entriesFromModels(models, now, now);
    if (entries.length > 0) out[accountId] = entries;
  }
  return out;
}

export function quotaEntriesByAccount(
  payload: ModelQuotaProgressPayload,
  now: number,
): Record<string, RateLimitEntry[]> {
  const out: Record<string, RateLimitEntry[]> = {};
  for (const account of payload.accounts ?? []) {
    if (!account.ok || !account.models?.length) continue;
    const entries = entriesFromModels(account.models, account.fetchedAt ?? now, now);
    if (entries.length > 0) out[account.accountId] = entries;
  }
  return out;
}

/**
 * 合并本地台账（hook / 日志 429）与官方额度进度：同一账号同一模型只留一条，
 * `resetAt` 更大的为准（更晚恢复），相等时保留本地条目（真触发过 429 的证据优先）。
 */
export function mergeRateLimitMaps(
  local: Record<string, RateLimitEntry[]>,
  quota: Record<string, RateLimitEntry[]>,
): Record<string, RateLimitEntry[]> {
  const out: Record<string, RateLimitEntry[]> = {};
  const accountIds = new Set([...Object.keys(local), ...Object.keys(quota)]);
  for (const accountId of accountIds) {
    const byModel = new Map<string, RateLimitEntry>();
    for (const entry of [...(local[accountId] ?? []), ...(quota[accountId] ?? [])]) {
      const key = entry.model ?? "\u0000unknown";
      const existing = byModel.get(key);
      if (!existing || entry.resetAt > existing.resetAt) {
        byModel.set(key, entry);
      }
    }
    if (byModel.size > 0) {
      out[accountId] = [...byModel.values()].sort((a, b) => a.resetAt - b.resetAt);
    }
  }
  return out;
}
