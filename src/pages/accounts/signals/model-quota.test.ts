import { describe, expect, it } from "vitest";

import {
  limitedEntriesFromQuotaMap,
  mergeRateLimitMaps,
  quotaEntriesByAccount,
} from "./model-quota";
import type { ModelQuotaProgressPayload, RateLimitEntry } from "@/lib/types";

const NOW = 1_800_000_000_000;

function payload(
  accounts: ModelQuotaProgressPayload["accounts"],
): ModelQuotaProgressPayload {
  return { accounts };
}

describe("quotaEntriesByAccount：官方额度进度 → 限流条目", () => {
  it("受限且 resetAt 在未来的模型转成条目，source=quota-api", () => {
    const out = quotaEntriesByAccount(
      payload([
        {
          accountId: "a1",
          ok: true,
          fetchedAt: NOW - 5_000,
          models: [
            {
              model: "glm-5.3-flash",
              status: "pending_auth",
              percent: 100,
              remainingPercent: 0,
              resetAt: NOW + 60_000,
              limited: true,
            },
          ],
        },
      ]),
      NOW,
    );
    expect(out).toEqual({
      a1: [
        {
          model: "glm-5.3-flash",
          resetAt: NOW + 60_000,
          firstSeenAt: NOW - 5_000,
          hitCount: 1,
          source: "quota-api",
          remainingPercent: 0,
        },
      ],
    });
  });

  it("只有剩余 0% 才算用完：limited=true 但剩余 30% 不生成；limited=false 但剩余 0% 仍生成", () => {
    const out = quotaEntriesByAccount(
      payload([
        {
          accountId: "a1",
          ok: true,
          fetchedAt: NOW,
          models: [
            {
              model: "m-inconsistent-used",
              status: "normal",
              percent: 70,
              remainingPercent: 30,
              resetAt: NOW + 60_000,
              limited: true,
            },
            {
              model: "m-inconsistent-zero",
              status: "normal",
              percent: 100,
              remainingPercent: 0,
              resetAt: NOW + 60_000,
              limited: false,
            },
          ],
        },
      ]),
      NOW,
    );
    expect(out.a1.map((e) => e.model)).toEqual(["m-inconsistent-zero"]);
    expect(out.a1[0].remainingPercent).toBe(0);
  });

  it("未用完（剩余 30%，如已用 70% 的 Normal）不生成限额标记", () => {
    const out = quotaEntriesByAccount(
      payload([
        {
          accountId: "a1",
          ok: true,
          fetchedAt: NOW,
          models: [
            {
              model: "deepseek-v4.1-flash",
              status: "normal",
              percent: 70,
              remainingPercent: 30,
              resetAt: NOW + 60_000,
              limited: false,
            },
          ],
        },
      ]),
      NOW,
    );
    expect(out).toEqual({});
  });

  it("resetAt 为 null 或已过期（窗口已重置）不生成标记", () => {
    const out = quotaEntriesByAccount(
      payload([
        {
          accountId: "a1",
          ok: true,
          fetchedAt: NOW,
          models: [
            {
              model: "m-null",
              status: "exhausted",
              percent: 100,
              remainingPercent: 0,
              resetAt: null,
              limited: true,
            },
            {
              model: "m-past",
              status: "exhausted",
              percent: 100,
              remainingPercent: 0,
              resetAt: NOW,
              limited: true,
            },
          ],
        },
      ]),
      NOW,
    );
    expect(out).toEqual({});
  });

  it("查询失败的账号（ok=false / 无 models）忽略，不影响其它账号", () => {
    const out = quotaEntriesByAccount(
      payload([
        { accountId: "bad", ok: false, error: "访问令牌不可用（HTTP 401）" },
        { accountId: "empty", ok: true, models: [] },
        {
          accountId: "good",
          ok: true,
          fetchedAt: NOW,
          models: [
            {
              model: "hy4.1-flash",
              status: "exhausted",
              percent: 100,
              remainingPercent: 0,
              resetAt: NOW + 1_000,
              limited: true,
            },
          ],
        },
      ]),
      NOW,
    );
    expect(Object.keys(out)).toEqual(["good"]);
  });

  it("同账号多个受限模型按输入顺序产出，fetchedAt 缺失时用 now 兜底", () => {
    const out = quotaEntriesByAccount(
      payload([
        {
          accountId: "a1",
          ok: true,
          models: [
            {
              model: "m1",
              status: "authorized",
              percent: 100,
              remainingPercent: 0,
              resetAt: NOW + 2_000,
              limited: true,
            },
            {
              model: "m2",
              status: "exhausted",
              percent: 100,
              remainingPercent: 0,
              resetAt: NOW + 1_000,
              limited: true,
            },
          ],
        },
      ]),
      NOW,
    );
    expect(out.a1.map((e) => e.model)).toEqual(["m1", "m2"]);
    expect(out.a1.every((e) => e.firstSeenAt === NOW)).toBe(true);
  });
});

describe("limitedEntriesFromQuotaMap：原始额度 map → 只含剩余 0% 的限额条目", () => {
  it("仅剩余 0% 且 resetAt 未过期生成条目，剩余 >0 的模型不进入限额标记", () => {
    const out = limitedEntriesFromQuotaMap(
      {
        a1: [
          {
            model: "hy4.1-flash",
            status: "normal",
            percent: 0,
            remainingPercent: 100,
            resetAt: null,
            limited: false,
          },
          {
            model: "deepseek-v4.1-flash",
            status: "normal",
            percent: 70,
            remainingPercent: 30,
            resetAt: NOW + 1_000,
            limited: false,
          },
          {
            model: "glm-5.3-flash",
            status: "pending_auth",
            percent: 100,
            remainingPercent: 0,
            resetAt: NOW + 60_000,
            limited: true,
          },
        ],
      },
      NOW,
    );
    expect(out.a1).toHaveLength(1);
    expect(out.a1[0]).toMatchObject({
      model: "glm-5.3-flash",
      remainingPercent: 0,
      source: "quota-api",
      resetAt: NOW + 60_000,
    });
  });

  it("resetAt 为 null / 已过期 / 剩余 >0 时整账号不产出条目", () => {
    const out = limitedEntriesFromQuotaMap(
      {
        a1: [
          {
            model: "m-past",
            status: "exhausted",
            percent: 100,
            remainingPercent: 0,
            resetAt: NOW,
            limited: true,
          },
          {
            model: "m-half",
            status: "normal",
            percent: 50,
            remainingPercent: 50,
            resetAt: NOW + 9_000,
            limited: false,
          },
        ],
        a2: [],
      },
      NOW,
    );
    expect(out).toEqual({});
  });
});

describe("mergeRateLimitMaps：本地台账与官方额度合并", () => {
  const entry = (model: string, resetAt: number, source: string): RateLimitEntry => ({
    model,
    resetAt,
    firstSeenAt: NOW,
    hitCount: 1,
    source,
  });

  it("并集：本地独有、官方独有、同账号多模型都保留并按 resetAt 升序", () => {
    const merged = mergeRateLimitMaps(
      { a1: [entry("local-model", NOW + 300, "workbuddy-cn")] },
      { a1: [entry("quota-model", NOW + 100, "quota-api")] },
    );
    expect(merged.a1.map((e) => e.model)).toEqual(["quota-model", "local-model"]);
  });

  it("同账号同模型：取 resetAt 更大的条目（更晚恢复）", () => {
    const merged = mergeRateLimitMaps(
      { a1: [entry("deepseek-v4.1-flash", NOW + 100, "workbuddy-cn")] },
      { a1: [entry("deepseek-v4.1-flash", NOW + 500, "quota-api")] },
    );
    expect(merged.a1).toHaveLength(1);
    expect(merged.a1[0].resetAt).toBe(NOW + 500);
    expect(merged.a1[0].source).toBe("quota-api");
  });

  it("同账号同模型 resetAt 相等：保留本地条目（真 429 证据优先）", () => {
    const merged = mergeRateLimitMaps(
      { a1: [entry("deepseek-v4.1-flash", NOW + 100, "workbuddy-cn")] },
      { a1: [entry("deepseek-v4.1-flash", NOW + 100, "quota-api")] },
    );
    expect(merged.a1[0].source).toBe("workbuddy-cn");
  });

  it("model=null（未知模型）按独立键处理，不与有模型的条目合并", () => {
    const merged = mergeRateLimitMaps(
      { a1: [entry(null as unknown as string, NOW + 100, "vscode-ext")] },
      { a1: [entry("glm-5.3-flash", NOW + 100, "quota-api")] },
    );
    expect(merged.a1).toHaveLength(2);
  });

  it("只存在于任一方的账号都进入结果；两边都为空则无该账号键", () => {
    const merged = mergeRateLimitMaps(
      { a1: [entry("m1", NOW + 1, "workbuddy-cn")] },
      { a2: [entry("m2", NOW + 2, "quota-api")] },
    );
    expect(Object.keys(merged).sort()).toEqual(["a1", "a2"]);
    expect(mergeRateLimitMaps({}, {})).toEqual({});
  });
});
