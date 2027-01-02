import { cn } from "@/lib/utils";
import type { ModelQuotaProgressEntry } from "@/lib/types";

import { formatRateLimitClock } from "./formatters";

/** 卡面模型简写最大长度（超出截断加 `…`；完整模型 ID 始终留在 tooltip）。 */
const MAX_MODEL_SHORT = 18;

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

/**
 * 词段切分表（按前缀扫描，带区分度的词优先）：
 * `flashctrl` 切成 `flash` + `ctrl`，`hy4flash-exp` 切成 `4` / `flash` / `exp`，
 * 不同变体（常规 / Ctrl / Exp）在卡面各有体现，不会被缩成同一个 `HY`。
 */
const MODEL_WORD_TOKENS = [
  "highspeed",
  "preview",
  "thinking",
  "reasoning",
  "instruct",
  "flash",
  "ctrl",
  "exp",
  "paid",
  "free",
  "turbo",
  "online",
  "latest",
  "trial",
  "mini",
  "lite",
  "vision",
  "pro",
  "coder",
  "chat",
] as const;

/** 额度类型：模型 ID 含 `paid` 词段 = 付费额度；其余（含 `-free` 与普通 ID）按免费额度。 */
export function quotaKindOf(model?: string | null): "free" | "paid" {
  const raw = model?.trim() ?? "";
  return /(?:^|[-_\s])paid(?:$|[-_\s])/i.test(raw) ? "paid" : "free";
}

/** 卡面额度类型标签：`免费` / `付费`。 */
export function quotaKindLabel(kind: "free" | "paid"): "免费" | "付费" {
  return kind === "paid" ? "付费" : "免费";
}

/**
 * 把紧挨着的字母串按已知词段拆开：`flashctrl` → `["flash", "ctrl"]`，
 * 不认识的整段保留，避免误拆品牌名或版本号。
 */
function splitWordRun(run: string): string[] {
  const out: string[] = [];
  let rest = run;
  while (rest.length > 0) {
    const lower = rest.toLowerCase();
    const matched = MODEL_WORD_TOKENS.find((word) => lower.startsWith(word));
    if (!matched) {
      out.push(rest);
      break;
    }
    out.push(rest.slice(0, matched.length));
    rest = rest.slice(matched.length);
  }
  return out;
}

/** 切分单个分隔段：`4.1flashctrl` → `4.1` / `flash` / `ctrl`，`k3.2` 保持一个 token。 */
function tokenizeChunk(chunk: string): string[] {
  const parts = chunk.match(/\d+(?:\.\d+)?|[A-Za-z]+/g) ?? [];
  const raw: string[] = [];
  for (const part of parts) {
    if (/^[A-Za-z]+$/.test(part)) {
      if (part.length > 1) raw.push(...splitWordRun(part));
      else raw.push(part);
    } else {
      raw.push(part);
    }
  }
  const tokens: string[] = [];
  for (let index = 0; index < raw.length; index += 1) {
    const current = raw[index];
    const next = raw[index + 1];
    // 单字母与数字相邻时合并：`k3.2`、`m4`、`v4.1`、`4o`
    if (next && /^[A-Za-z]$/.test(current) && /^\d/.test(next)) {
      tokens.push(`${current}${next}`);
      index += 1;
    } else if (next && /^\d/.test(current) && /^[A-Za-z]$/.test(next)) {
      tokens.push(`${current}${next}`);
      index += 1;
    } else {
      tokens.push(current);
    }
  }
  return tokens;
}

function tokenizeModelRest(rest: string): string[] {
  // 只按连字符 / 下划线 / 空白分段；点号属于版本号（`4.1`、`5.3`）不能拆。
  const chunks = rest.split(/[-_\s]+/).filter(Boolean);
  const tokens: string[] = [];
  for (const chunk of chunks) tokens.push(...tokenizeChunk(chunk));
  return tokens;
}

/** 单个 token 的展示写法：`flash`→`Flash`、`k3.2`→`K3.2`、`v4.1`→`V4.1`、`4o` 保持。 */
function formatModelToken(token: string): string {
  if (/^\d+(?:\.\d+)?$/.test(token)) return token;
  if (/^v\d/i.test(token)) return `V${token.slice(1)}`;
  return `${token[0].toUpperCase()}${token.slice(1)}`;
}

/** 版本段拼接：过滤额度类型词（`paid`/`free`，由独立标签展示），其余格式化后空格分隔。 */
function tokensToVersion(tokens: string[]): string {
  return tokens
    .filter((token) => {
      const lower = token.toLowerCase();
      return lower !== "paid" && lower !== "free";
    })
    .map(formatModelToken)
    .join(" ");
}

/** 拆出品牌简写与版本段；不认识的品牌返回 `null`（保留清洗后的原名）。 */
function parseQuotaBrand(cleaned: string): { brand: string; version: string } | null {
  // Claude 两种命名（`claude-sonnet-4-5` / `claude-3-5-sonnet`）都归到子系列当短名，
  // 版本放后面：`Sonnet 4.5` / `Sonnet 3.5`。
  if (/^claude(?=$|[-_.\s]|\d)/i.test(cleaned)) {
    const rest = cleaned.slice("claude".length).replace(/^[-_.\s]+/, "");
    const tokens = tokenizeModelRest(rest);
    const familyIndex = tokens.findIndex((token) =>
      ["opus", "sonnet", "haiku"].includes(token.toLowerCase()),
    );
    if (familyIndex >= 0) {
      const family = tokens[familyIndex].toLowerCase();
      const others = tokens.filter((_, index) => index !== familyIndex);
      const allNumeric = others.length > 0 && others.every((token) => /^\d+$/.test(token));
      return {
        brand: family[0].toUpperCase() + family.slice(1),
        version: allNumeric ? others.join(".") : tokensToVersion(others),
      };
    }
    return { brand: "Claude", version: tokensToVersion(tokens) };
  }
  for (const [pattern, brand] of BRAND_SHORT) {
    const rest = cleaned.replace(pattern, "");
    if (rest !== cleaned) {
      return { brand, version: tokensToVersion(tokenizeModelRest(rest)) };
    }
  }
  return null;
}

/**
 * 模型 ID → 卡面简写，保留区分变体的关键信息（不再把 `flash` / `ctrl` / `exp` 一律抹掉）：
 * - `deepseek-v4.1-flash` → `DS V4.1 Flash`
 * - `hy4.1-flash` → `HY 4.1 Flash`
 * - `hy4.1flashctrl` → `HY 4.1 Flash Ctrl`
 * - `hy4flash-exp` → `HY 4 Flash Exp`
 * - `glm-5.3-flash` → `GLM 5.3 Flash`
 * - `claude-sonnet-4-5-20250929` → `Sonnet 4.5`
 *
 * `paid` / `free` 这类额度类型词从名称里去掉，由 [`quotaKindOf`] 转成独立标签（免费 / 付费）；
 * 未知品牌按同样规则保留清洗后的名称，超过 18 字符截断加 `…`；空 / `unknown` 返回「未知」。
 * 完整模型 ID 始终留在 tooltip。
 */
export function formatQuotaModelShort(model?: string | null): string {
  const raw = model?.trim() ?? "";
  if (!raw || raw.toLowerCase() === "unknown") return "未知";
  const cleaned = raw.replace(/[-_]?\d{8}$/, "").trim();
  if (!cleaned) return "未知";
  const tokens = tokenizeModelRest(cleaned);
  const hasVisible = tokens.some((token) => {
    const lower = token.toLowerCase();
    return lower !== "paid" && lower !== "free";
  });
  if (!hasVisible) return "未知";
  const parsed = parseQuotaBrand(cleaned);
  const label = parsed
    ? [parsed.brand, parsed.version].filter(Boolean).join(" ")
    : tokensToVersion(tokens);
  return label.length > MAX_MODEL_SHORT ? `${label.slice(0, MAX_MODEL_SHORT - 1)}…` : label;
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

/** 悬浮提示正文：逐模型列「完整 ID · 剩余百分比 · 额度类型 · 用完时的重置时刻」。 */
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
      const kind = quotaKindLabel(quotaKindOf(item.model));
      return `${item.model} 剩余 ${item.remainingPercent}%${reset}（${kind}额度）`;
    })
    .join("\n");
}

/** 额度颜色档位：越接近用完越醒目（中灰 → 浅橙 → 实橙 → 实红）。 */
export type QuotaTier = "plenty" | "low" | "critical" | "empty";

/**
 * 剩余百分比 → 颜色档位（纯函数，边界固定）：
 * - `plenty`：50–100%，充足，中性色；
 * - `low`：20–49%，偏少，浅橙提醒；
 * - `critical`：1–19%，告急，实心橙 + 反色文字；
 * - `empty`：0%，用完，实心红 + 反色文字（最高优先级）。
 */
export function quotaTierOf(remainingPercent: number): QuotaTier {
  if (remainingPercent <= 0) return "empty";
  if (remainingPercent < 20) return "critical";
  if (remainingPercent < 50) return "low";
  return "plenty";
}

/**
 * 四档配色（字面量类名，Tailwind 可静态扫描，不在运行时拼 `bg-${x}`）。
 *
 * 实心档的反色文字用 `text-background`（与主题背景相反）：浅色主题是深橙/深红底配白字，
 * 深色主题是亮橙/亮红底配深字，两套主题下都有足够对比度；不写死 `text-white`。
 */
const QUOTA_TIER_CLASS: Record<QuotaTier, string> = {
  plenty: "bg-muted text-muted-foreground",
  low: "bg-warning-soft font-medium text-warning",
  critical: "bg-warning font-semibold text-background",
  empty: "bg-danger font-semibold text-background",
};

/**
 * 官方模型额度百分比行（每个可见模型一个标签；颜色随剩余额度分四档递进）。
 *
 * - 常规卡与紧凑卡都逐模型渲染为可自动换行的小标签：`<模型简写> <免费/付费> <X%>`；
 *   档位见 [`quotaTierOf`]：充足中性、20–49% 浅橙、1–19% 实橙、0% 实红；
 * - 容器用 `flex-wrap`（不再单行截断成 `…`），模型多时自然折行；
 * - 模型简写用 [`formatQuotaModelShort`]（保留 Flash / Ctrl / Exp 等变体差异），
 *   额度类型用 [`quotaKindOf`] 区分免费 / 付费；完整模型 ID 与明细在 tooltip 里；
 * - 「用完」仍只按剩余 0% 判定（0% 才有 `HH:MM 重置`），档位只影响配色与字重。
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
  return (
    <div
      className={cn(
        "flex min-w-0 flex-wrap items-center gap-1.5 text-[11px] leading-4",
        compact ? "px-3.5 pb-1" : "px-5 pb-1",
      )}
      title={tooltip}
    >
      <span className="text-muted-foreground">模型额度</span>
      {rows.map((row) => {
        const tier = quotaTierOf(row.remainingPercent);
        const exhausted = tier === "empty";
        const kind = quotaKindOf(row.model);
        const reset =
          !compact && exhausted && row.resetAt && row.resetAt > now
            ? ` · ${formatRateLimitClock(row.resetAt, now)} 重置`
            : "";
        return (
          <span
            key={row.model}
            className={cn(
              "rounded tabular-nums whitespace-nowrap",
              compact ? "px-1 py-0.5" : "px-1.5 py-0.5",
              QUOTA_TIER_CLASS[tier],
            )}
          >
            {formatQuotaModelShort(row.model)}{" "}
            <span
              className={cn(
                "rounded px-0.5 text-[10px]",
                kind === "paid" ? "font-medium opacity-90" : "opacity-75",
              )}
            >
              {quotaKindLabel(kind)}
            </span>{" "}
            {row.remainingPercent}%{reset}
          </span>
        );
      })}
    </div>
  );
}
