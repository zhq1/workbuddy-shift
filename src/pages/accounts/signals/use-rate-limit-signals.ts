import { useEffect, useMemo, useRef, useState } from "react";

import { useVisibleInterval } from "@/hooks/use-visible-interval";
import * as api from "@/lib/api";
import type {
  ModelQuotaProgressEntry,
  RateLimitBorrowed,
  RateLimitEntry,
} from "@/lib/types";
import {
  limitedEntriesFromQuotaMap,
  mergeRateLimitMaps,
  QUOTA_REFRESH_INTERVAL_MS,
} from "./model-quota";
import {
  RATE_LIMIT_FETCH_FLOOR_MS,
  shouldFetchRateLimits,
} from "./rate-limit-throttle";

/**
 * 限额：CLI / WorkBuddy 由后端 hook 信号实时入账并推送，这里只兜底 IDE 日志扫描。
 *
 * 节流基准是「上次成功拉取的时刻」（前端自己记 `Date.now()`），不用 payload 的
 * `scannedAt`：后者是后端上次真正扫描日志的时刻，可能已经过去几分钟，拿它做前端节流
 * 会让刚进页面时拉不到台账（chip 要等下一轮才出现）。后端命中缓存时该接口廉价，
 * 真正的日志扫描由后端自己按 1 分钟节流。
 */

/**
 * 模型限额台账（后端合并两条通路）：一次返回全部账号，这里转成「账号 id -> 受限模型」。
 *
 * 容错：老版本后端没有该命令、或本次拉取失败时**保留上一次的台账**——一次瞬时失败
 * 不应该把已经渲染出来的 chip 全部抹掉；首次加载时 map 本就为空，保留也不会误显示。
 *
 * 官方额度补充：对传入的**全部可见账号**再查官方 `/v2/chat/rate-limit/progress`
 * （每批 20 个账号、约 2 分钟一轮 + 后端 120s 缓存，小消耗）；它只用当前 access token，
 * refresh token 已吊销也能查。原始百分比存 `modelQuotaMap` 供卡片展示；只有剩余 0% 的
 * 模型并入限额标记，与本地 429 按「同账号同模型取更晚 resetAt」合并（见 `model-quota.ts`）。
 */
export function useRateLimitSignals(accountIds: string[] = []) {
  const [localMap, setLocalMap] = useState<Record<string, RateLimitEntry[]>>({});
  const [quotaByAccount, setQuotaByAccount] = useState<
    Record<string, ModelQuotaProgressEntry[]>
  >({});
  /** 跨客户端兜底（13-B）：只在后端给出 borrowed 时才有值。 */
  const [rateLimitBorrowedMap, setRateLimitBorrowedMap] = useState<
    Record<string, RateLimitBorrowed>
  >({});
  /**
   * 「限额监听」开关（设置页）：关闭后不扫描、不渲染限额 chip。
   * `null` = 配置尚未读到，不得按默认 true 先扫一轮（关闭开关后进账号页会闪 chip / 误请求）。
   */
  const [rateLimitEnabled, setRateLimitEnabled] = useState<boolean | null>(null);
  /** 上次成功拉取的时刻（`Date.now()`）；`0` = 本进程还没成功拉过。 */
  const lastFetchAtRef = useRef(0);
  /** 最新一批需要查官方额度的账号 id（渲染期同步到 ref，供异步函数读取）。 */
  const quotaIdsRef = useRef<string[]>([]);
  quotaIdsRef.current = accountIds;
  const accountKey = accountIds.join("\u0000");
  /** 上次完整成功拉取官方额度的时刻；`0` = 还没拉过。 */
  const lastQuotaAtRef = useRef(0);

  async function loadQuotas(force = false) {
    if (rateLimitEnabled !== true) return;
    const ids = [...new Set(quotaIdsRef.current)].sort();
    if (ids.length === 0) {
      setQuotaByAccount((prev) => (Object.keys(prev).length > 0 ? {} : prev));
      lastQuotaAtRef.current = Date.now();
      return;
    }
    const now = Date.now();
    if (!force && now - lastQuotaAtRef.current < QUOTA_REFRESH_INTERVAL_MS) return;
    const updates: Record<string, ModelQuotaProgressEntry[]> = {};
    let failed = false;
    // 每批 ≤20 个账号串行请求（后端每账号一次官方查询、4 并发、120s 缓存）：
    // 避免一次性打爆官方接口；账号多时也只是 2 分钟分片轮转，不叠加并发。
    for (let index = 0; index < ids.length; index += 20) {
      try {
        const payload = await api.getModelQuotaProgress(ids.slice(index, index + 20));
        for (const account of payload.accounts ?? []) {
          if (account.ok && account.models) updates[account.accountId] = account.models;
        }
      } catch {
        failed = true;
      }
    }
    if (Object.keys(updates).length > 0) {
      setQuotaByAccount((prev) => ({ ...prev, ...updates }));
    }
    // 全部批次成功才推进节流基准：失败时下一轮页面轮询立刻重试（失败账号后端只缓存 20s）。
    if (!failed) lastQuotaAtRef.current = Date.now();
  }

  async function loadRateLimits(options?: { force?: boolean }) {
    if (rateLimitEnabled !== true) return;
    if (!shouldFetchRateLimits(Date.now(), lastFetchAtRef.current, options?.force)) {
      return;
    }
    try {
      const payload = await api.getRateLimits();
      const next: Record<string, RateLimitEntry[]> = {};
      const borrowed: Record<string, RateLimitBorrowed> = {};
      for (const entry of payload.accounts ?? []) {
        if (entry.limited?.length) next[entry.accountId] = entry.limited;
        if (entry.borrowed) borrowed[entry.accountId] = entry.borrowed;
      }
      setLocalMap(next);
      setRateLimitBorrowedMap(borrowed);
      // 只在成功时推进节流基准：失败后下一轮立刻重试，不让一次瞬时失败把刷新推迟 1 分钟。
      lastFetchAtRef.current = Date.now();
    } catch {
      // 保留上一次的台账（见上方容错说明），不弹错误、不影响账号页其它功能。
    }
    // 本地台账刷新时顺带刷新官方额度（后端按账号缓存 90s，命中缓存时不发网络请求）。
    void loadQuotasRef.current();
  }

  // 事件监听与定时器都需要「最新」的刷新函数：直接闭包捕获会指向旧引用。
  const loadRateLimitsRef = useRef(loadRateLimits);
  loadRateLimitsRef.current = loadRateLimits;
  const loadQuotasRef = useRef(loadQuotas);
  loadQuotasRef.current = loadQuotas;

  // 账号集合变化（如某账号被标为需重登）时立即查一次官方额度，不等下一轮轮询。
  useEffect(() => {
    if (rateLimitEnabled !== true) return;
    void loadQuotasRef.current(true);
  }, [accountKey, rateLimitEnabled]);

  // 兜底轮询：页面可见时按防抖下限（20s）唤醒，由 shouldFetchRateLimits 决定是否真拉。
  // 定时器必须比刷新间隔（1 分钟）更密：如果两者相等，每次 tick 都会因为「上次拉取
  // 晚了 200ms」而差一点点不够间隔，刷新实际退化成 2 倍间隔。
  // 图标何时消失由卡片本地按 `resetAt` 每秒判定，不依赖这里的轮询。
  useVisibleInterval(
    () => void loadRateLimits(),
    RATE_LIMIT_FETCH_FLOOR_MS,
    rateLimitEnabled === true,
  );

  // 后端入账 hook 事件后推送 → 立即拉取，秒级更新；这一路不看节流。
  useEffect(() => {
    if (api.isWebui()) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void api.listenDesktopEvent("rate-limits-updated", () => {
      void loadRateLimitsRef.current({ force: true });
    }).then((fn) => {
      if (disposed) {
        fn();
        return;
      }
      unlisten = fn;
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  // 配置读取失败（旧版本后端没有该命令）按默认开启处理，不影响账号页其它功能。
  useEffect(() => {
    let cancelled = false;
    void api
      .getRateLimitConfig()
      .then((config) => {
        if (!cancelled) setRateLimitEnabled(config.enabled);
      })
      .catch(() => {
        if (!cancelled) setRateLimitEnabled(true);
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const quotaLimitedMap = useMemo(
    () => limitedEntriesFromQuotaMap(quotaByAccount, Date.now()),
    [quotaByAccount],
  );
  const rateLimitMap = useMemo(
    () => mergeRateLimitMaps(localMap, quotaLimitedMap),
    [localMap, quotaLimitedMap],
  );
  return {
    rateLimitMap,
    rateLimitBorrowedMap,
    rateLimitEnabled,
    modelQuotaMap: quotaByAccount,
  };
}
