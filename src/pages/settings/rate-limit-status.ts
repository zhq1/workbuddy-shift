import type { RateLimitHookStatus } from "@/lib/types";

/** hook 接入动作的展示计划（纯函数，供设置页渲染与单测共用）。 */
export interface HookInstallPlan {
  /** 是否存在至少一个已安装客户端（数据根存在）；没有则没有可接入对象。 */
  hasTargets: boolean;
  /** 已接入的客户端数量。 */
  installedCount: number;
  /** 已安装但尚未接入的客户端标签（用于提示还差哪几个）。 */
  missingLabels: string[];
  /** 是否渲染「接入 / 补齐接入」按钮。 */
  showInstall: boolean;
  /** 接入按钮文案：未接入 = 接入 hook；部分接入 = 补齐接入（还差 N 个）；脚本丢失 = 重新接入。 */
  installLabel: string;
  /** 是否渲染「卸载 hook」按钮。 */
  showUninstall: boolean;
}

/**
 * 把 hook 状态折算成按钮计划。
 *
 * 旧实现在 `status.installed` 为 true 时只给「卸载 hook」：一旦两处客户端里只有一处接入
 * （例如另一处配置被手改/写入失败），界面上没有任何「补齐接入」入口，只能先卸载再接入。
 * 这里把「部分接入」显式暴露出来：`missingLabels` 说清缺哪几个，按钮直接按 `onInstall`
 * 的幂等语义补齐，不改已有接入项。
 */
export function hookInstallPlan(status: RateLimitHookStatus | null | undefined): HookInstallPlan {
  const existing = (status?.targets ?? []).filter((target) => target.exists);
  const installed = existing.filter((target) => target.installed);
  const missing = existing.filter((target) => !target.installed);
  const installedAny = Boolean(status?.installed);
  const hasTargets = existing.length > 0;
  // 已接入但仍有缺口：补齐；未接入但目标存在：接入（含「脚本丢失、配置还在」的修复场景）。
  const showInstall = hasTargets && (missing.length > 0 || !installedAny);
  const installLabel = !installedAny
    ? "接入 hook"
    : missing.length > 0
      ? `补齐接入（还差 ${missing.length} 个）`
      : "重新接入 hook";
  return {
    hasTargets,
    installedCount: installed.length,
    missingLabels: missing.map((target) => target.label),
    showInstall,
    installLabel,
    showUninstall: installedAny,
  };
}

/** 时间戳 → 本地可读时间（`YYYY-MM-DD HH:mm:ss`）；缺失或非法返回空串。 */
export function formatRateLimitTimestamp(ts?: number | null): string {
  if (typeof ts !== "number" || !Number.isFinite(ts) || ts <= 0) return "";
  const date = new Date(ts);
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(
    date.getHours(),
  )}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`;
}
