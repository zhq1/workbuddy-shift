import { cn } from "@/lib/utils";
import type { ModelQuotaProgressEntry } from "@/lib/types";

import { formatRateLimitClock } from "./formatters";

/** 展示顺序：剩余百分比升序（用完的排最前），同百分比按模型名稳定排序。 */
export function sortQuotaModels(
  quota: ModelQuotaProgressEntry[] | undefined,
): ModelQuotaProgressEntry[] {
  return [...(quota ?? [])].sort(
    (left, right) =>
      left.remainingPercent - right.remainingPercent ||
      left.model.localeCompare(right.model),
  );
}

/** 悬浮提示正文：逐模型列「剩余百分比 · 用完时的重置时刻」。 */
export function quotaTooltipText(
  quota: ModelQuotaProgressEntry[] | undefined,
  now: number,
): string {
  return sortQuotaModels(quota)
    .map((item) => {
      const reset =
        item.remainingPercent <= 0 && item.resetAt && item.resetAt > now
          ? ` · ${formatRateLimitClock(item.resetAt, now)} 重置`
          : "";
      return `${item.model} 剩余 ${item.remainingPercent}%${reset}`;
    })
    .join("\n");
}

/**
 * 官方模型额度百分比行（每个可见模型一个百分比；剩余 0% 才标红并显示重置时刻）。
 *
 * - 常规卡：逐模型小标签 `model 剩余X%`；用完的（剩余 0%）用 danger 配色并附 `HH:MM 重置`；
 * - 紧凑卡：只留一行 `模型额度 100% · 30% · 0%`，完整明细在 title/tooltip 里。
 *
 * 「用完」只按剩余 0% 判定：剩余 >0（例如已用 70% 剩 30%）是正常提示，不算限流。
 */
export function ModelQuotaSummary({
  quota,
  now,
  compact = false,
}: {
  quota?: ModelQuotaProgressEntry[];
  now: number;
  compact?: boolean;
}) {
  const rows = sortQuotaModels(quota);
  if (rows.length === 0) return null;
  const tooltip = quotaTooltipText(rows, now);
  if (compact) {
    return (
      <div
        className="truncate px-3.5 pb-1 text-[11px] leading-4 text-muted-foreground"
        title={tooltip}
      >
        模型额度{" "}
        <span className="tabular-nums text-foreground">
          {rows.map((row) => `${row.remainingPercent}%`).join(" · ")}
        </span>
      </div>
    );
  }
  return (
    <div
      className="flex min-w-0 flex-wrap items-center gap-1.5 px-5 pb-1 text-[11px] leading-4"
      title={tooltip}
    >
      <span className="text-muted-foreground">模型额度</span>
      {rows.map((row) => {
        const exhausted = row.remainingPercent <= 0;
        const reset =
          exhausted && row.resetAt && row.resetAt > now
            ? ` · ${formatRateLimitClock(row.resetAt, now)} 重置`
            : "";
        return (
          <span
            key={row.model}
            className={cn(
              "rounded px-1.5 py-0.5 tabular-nums",
              exhausted ? "bg-danger-soft font-medium text-danger" : "bg-muted text-muted-foreground",
            )}
          >
            {row.model} {row.remainingPercent}%{reset}
          </span>
        );
      })}
    </div>
  );
}
