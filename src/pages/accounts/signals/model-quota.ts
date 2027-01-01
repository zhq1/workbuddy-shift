import type { ModelQuotaProgressPayload, RateLimitEntry } from "@/lib/types";

/**
 * 官方免费额度进度 → 限流条目（纯函数）。
 *
 * 只把「受限且恢复时刻仍在未来」的模型转成 `RateLimitEntry`：
 * - `limited` 由后端算好（非 normal 或已用满 100%）；
 * - `resetAt` 缺失或已过期（窗口已重置）不展示，避免显示「限额至 00:00」这类过期标记；
 * - `source` 固定 `quota-api`（卡片 tooltip 显示「来自官方额度」）。
 *
 * 查询失败（ok=false）或没有受限模型的账号不产出条目。
 */
export function quotaEntriesByAccount(
  payload: ModelQuotaProgressPayload,
  now: number,
): Record<string, RateLimitEntry[]> {
  const out: Record<string, RateLimitEntry[]> = {};
  for (const account of payload.accounts ?? []) {
    if (!account.ok || !account.models?.length) continue;
    const entries: RateLimitEntry[] = [];
    for (const model of account.models) {
      if (!model.limited) continue;
      if (typeof model.resetAt !== "number" || model.resetAt <= now) continue;
      entries.push({
        model: model.model,
        resetAt: model.resetAt,
        firstSeenAt: account.fetchedAt ?? now,
        hitCount: 1,
        source: "quota-api",
      });
    }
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
