import { describe, expect, it } from "vitest";

import { formatRateLimitTimestamp, hookInstallPlan } from "./rate-limit-status";
import type { RateLimitHookStatus, RateLimitHookTarget } from "@/lib/types";

function target(label: string, exists: boolean, installed: boolean): RateLimitHookTarget {
  return { label, path: `/tmp/${label}/settings.json`, exists, installed };
}

function status(
  targets: RateLimitHookTarget[],
  installed: boolean,
): RateLimitHookStatus {
  return { scriptPath: "/tmp/hook.sh", scriptExists: true, eventsPath: "/tmp/events.jsonl", installed, targets };
}

describe("hookInstallPlan：逐状态覆盖接入 / 补齐 / 卸载按钮", () => {
  it("未加载状态（null/undefined）：无按钮、无目标", () => {
    for (const value of [null, undefined]) {
      const plan = hookInstallPlan(value);
      expect(plan.hasTargets).toBe(false);
      expect(plan.showInstall).toBe(false);
      expect(plan.showUninstall).toBe(false);
      expect(plan.missingLabels).toEqual([]);
    }
  });

  it("没有已安装客户端（数据根都不存在）：无按钮", () => {
    const plan = hookInstallPlan(
      status([target("codebuddy", false, false), target("workbuddy", false, false)], false),
    );
    expect(plan.hasTargets).toBe(false);
    expect(plan.showInstall).toBe(false);
    expect(plan.showUninstall).toBe(false);
  });

  it("有客户端但未接入：显示「接入 hook」，不显示卸载", () => {
    const plan = hookInstallPlan(
      status(
        [
          target("codebuddy", true, false),
          target("workbuddy", true, false),
          target("workbuddy-ai", false, false),
        ],
        false,
      ),
    );
    expect(plan.hasTargets).toBe(true);
    expect(plan.installedCount).toBe(0);
    expect(plan.missingLabels).toEqual(["codebuddy", "workbuddy"]);
    expect(plan.showInstall).toBe(true);
    expect(plan.installLabel).toBe("接入 hook");
    expect(plan.showUninstall).toBe(false);
  });

  it("全部已接入：只显示「卸载 hook」", () => {
    const plan = hookInstallPlan(
      status(
        [target("codebuddy", true, true), target("workbuddy", true, true)],
        true,
      ),
    );
    expect(plan.installedCount).toBe(2);
    expect(plan.missingLabels).toEqual([]);
    expect(plan.showInstall).toBe(false);
    expect(plan.showUninstall).toBe(true);
  });

  it("部分接入（一处接入、一处缺失）：显示「补齐接入（还差 N 个）」+ 卸载，并列出缺失标签", () => {
    const plan = hookInstallPlan(
      status(
        [
          target("codebuddy", true, true),
          target("workbuddy", true, false),
          target("workbuddy-ai", true, false),
        ],
        true,
      ),
    );
    expect(plan.installedCount).toBe(1);
    expect(plan.missingLabels).toEqual(["workbuddy", "workbuddy-ai"]);
    expect(plan.showInstall).toBe(true);
    expect(plan.installLabel).toBe("补齐接入（还差 2 个）");
    expect(plan.showUninstall).toBe(true);
  });

  it("脚本丢失（installed=false 但目标配置仍登记）：显示「接入 hook」且不显示卸载", () => {
    const plan = hookInstallPlan(
      status(
        [target("codebuddy", true, true), target("workbuddy", true, false)],
        false,
      ),
    );
    expect(plan.showInstall).toBe(true);
    expect(plan.installLabel).toBe("接入 hook");
    expect(plan.showUninstall).toBe(false);
    expect(plan.missingLabels).toEqual(["workbuddy"]);
  });

  it("不存在的目标不计入缺少数量", () => {
    const plan = hookInstallPlan(
      status(
        [
          target("codebuddy", true, true),
          target("workbuddy", false, false),
          target("workbuddy-ai", true, true),
        ],
        true,
      ),
    );
    expect(plan.missingLabels).toEqual([]);
    expect(plan.showInstall).toBe(false);
    expect(plan.installedCount).toBe(2);
  });
});

describe("formatRateLimitTimestamp", () => {
  it("空值与非法值返回空串", () => {
    expect(formatRateLimitTimestamp(undefined)).toBe("");
    expect(formatRateLimitTimestamp(null)).toBe("");
    expect(formatRateLimitTimestamp(0)).toBe("");
    expect(formatRateLimitTimestamp(-1)).toBe("");
    expect(formatRateLimitTimestamp(Number.NaN)).toBe("");
    expect(formatRateLimitTimestamp(Number.POSITIVE_INFINITY)).toBe("");
  });

  it("有效时间戳格式化为本地时间 YYYY-MM-DD HH:mm:ss", () => {
    const out = formatRateLimitTimestamp(new Date(2027, 0, 1, 9, 5, 7).getTime());
    expect(out).toBe("2027-01-01 09:05:07");
  });
});
