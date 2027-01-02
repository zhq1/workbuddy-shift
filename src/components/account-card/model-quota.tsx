import { cn } from "@/lib/utils";
import type { ModelQuotaProgressEntry } from "@/lib/types";

import { formatRateLimitClock } from "./formatters";

/** 卡面模型简写最大长度（超出截断加 `…`；完整模型 ID 始终留在 tooltip）。 */
const MAX_MODEL_SHORT = 12;

/** 与额度状态无关的常见后缀：去掉后名称更短，语义不变。 */
const QUOTA_NOISE_SUFFIXES = [
  "flashctrl",
  "flash",
  "paid",
  "free",
  "exp",
  "ctrl",
  "preview",
  "lite",
  "thinking",
  "online",
  "latest",
] as const;

/**
 * 品牌前缀 → 卡面短名。大小写不敏感，且要求后接分隔符 / 数字 / 结尾，
 * 避免把 `hybrid-*` 这类近似词误认成 `hy`。
 */
const BRAND_SHORT: ReadonlyArray<readonly [RegExp, string]> = [
  [/^deepseek(?=$|[-_.\s]|\d)/i, "DS"],
  [/^hunyuan(?=$|[-_.\s]|\d)/i, "HY"],
  [/^hy(?=$|[-_.\s]|\d)/i, "HY"],
  [/^glm(?=$|[-_.\s]|\d)/i, "GLM"],
  [/^kimi(?=$|[-_.\s]|\d)/i, "Kimi"],
  [/^minimax(?=$|[-_.\s]|\d)/i, "MiniMax"],
  [/^openai(?=$|[-_.\s]|\d)/i, "GPT"],
  [/^gpt(?=$|[-_.\s]|\d)/i, "GPT"],
  [/^gemini(?=$|[-_.\s]|\d)/i, "Gemini"],
  [/^qwen(?=$|[-_.\s]|\d)/i, "Qwen"],
  [/^doubao(?=$|[-_.\s]|\d)/i, "Doubao"],
  [/^ernie(?=$|[-_.\s]|\d)/i, "Ernie"],
];

/** 反复剥离日期戳（`-20250929`）与噪音后缀，含直接粘连写法（`hy4.1flashctrl`）。 */
function stripQuotaNoise(raw: string): string {
  let value = raw;
  for (let pass = 0; pass < 8; pass += 1) {
    const before = value;
    value = value.replace(/[-_]?\d{8}$/, "");
    for (const suffix of QUOTA_NOISE_SUFFIXES) {
      value = value.replace(new RegExp(`[-_]?${suffix}$`, "i"), "");
    }
    if (value === before) break;
  }
  return value.trim();
}

/** 拆出品牌简写与版本段；不认识的品牌返回 `null`（保留清理后的原名）。 */
function parseQuotaBrand(cleaned: string): { brand: string; version: string } | null {
  // Claude 两种命名（`claude-sonnet-4-5` / `claude-3-5-sonnet`）都归到子系列当短名，
  // 版本放后面：`Sonnet 4.5` / `Sonnet 3.5`，比 `Claude …` 更短也更一目了然。
  if (/^claude(?=$|[-_.\s]|\d)/i.test(cleaned)) {
    const rest = cleaned.slice("claude".length).replace(/^[-_.\s]+/, "");
    const tokens = rest.split(/[-_.\s]+/).filter(Boolean);
    const familyIndex = tokens.findIndex((token) =>
      ["opus", "sonnet", "haiku"].includes(token.toLowerCase()),
    );
    if (familyIndex >= 0) {
      const family = tokens[familyIndex].toLowerCase();
      return {
        brand: family[0].toUpperCase() + family.slice(1),
        version: tokens.filter((_, index) => index !== familyIndex).join("-"),
      };
    }
    return { brand: "Claude", version: tokens.join("-") };
  }
  for (const [pattern, brand] of BRAND_SHORT) {
    const rest = cleaned.replace(pattern, "");
    if (rest !== cleaned) return { brand, version: rest };
  }
  return null;
}

/** 版本段归一：`4-5` → `4.5`、连字符改空格、`v4` → `V4`、`k3.2` → `K3.2`。 */
function normalizeQuotaVersion(version: string): string {
  const compact = version.replace(/^[-_.\s]+|[-_.\s]+$/g, "");
  if (!compact) return "";
  return compact
    .replace(/^(\d+)[-_](\d+)(?=[-_]|$)/, "$1.$2")
    .replace(/[-_]+/g, " ")
    .replace(/\s+/g, " ")
    .replace(/\bv(?=\d)/gi, "V")
    .replace(/\b([a-z])(?=\d)/g, (letter) => letter.toUpperCase())
    .replace(/\b[a-z]/g, (letter) => letter.toUpperCase());
}

/**
 * 模型 ID → 卡面简写，便于一眼分辨是哪个模型：
 * `deepseek-v4.1-flash` → `DS V4.1`、`glm-5.3-flash` → `GLM 5.3`、`hy4.1-flash` → `HY 4.1`；
 * `claude-sonnet-4-5-20250929` → `Sonnet 4.5`；未知品牌去掉噪音后缀后保留原名（超 12 字符截断）。
 * 空 / `unknown` 返回「未知」。完整模型 ID 始终留在 tooltip，不丢真名。
 */
export function formatQuotaModelShort(model?: string | null): string {
  const raw = model?.trim() ?? "";
  if (!raw || raw.toLowerCase() === "unknown") return "未知";
  const cleaned = stripQuotaNoise(raw);
  if (!cleaned) return "未知";
  const parsed = parseQuotaBrand(cleaned);
  const label = parsed
    ? [parsed.brand, normalizeQuotaVersion(parsed.version)].filter(Boolean).join(" ")
    : cleaned;
  return label.length > MAX_MODEL_SHORT
    ? `${label.slice(0, MAX_MODEL_SHORT - 1)}…`
    : label;
}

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
 * - 常规卡：逐模型小标签 `<模型简写> X%`；用完的（剩余 0%）用 danger 配色并附 `HH:MM 重置`；
 * - 紧凑卡：只留一行 `模型额度 <简写> X% · …`，完整模型 ID 与明细在 title/tooltip 里。
 * - 卡面用 [`formatQuotaModelShort`] 的简写（`deepseek-v4.1-flash` → `DS V4.1`），tooltip 保留原 ID。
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
          {rows
            .map((row) => `${formatQuotaModelShort(row.model)} ${row.remainingPercent}%`)
            .join(" · ")}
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
            {formatQuotaModelShort(row.model)} {row.remainingPercent}%{reset}
          </span>
        );
      })}
    </div>
  );
}
