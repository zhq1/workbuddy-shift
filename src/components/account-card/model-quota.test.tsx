import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { ModelQuotaProgressEntry } from "@/lib/types";

import { formatRateLimitClock } from "./formatters";
import {
  formatQuotaModelShort,
  ModelQuotaSummary,
  quotaKindLabel,
  quotaKindOf,
  quotaTierOf,
  quotaTooltipText,
  sortQuotaModels,
} from "./model-quota";

const NOW = new Date(2027, 0, 1, 9, 0, 0).getTime();
const RESET = NOW + 12 * 60 * 60 * 1000 + 12 * 60 * 1000;

function row(
  model: string,
  remainingPercent: number,
  resetAt: number | null,
): ModelQuotaProgressEntry {
  return {
    model,
    status: remainingPercent === 0 ? "pending_auth" : "normal",
    percent: 100 - remainingPercent,
    remainingPercent,
    resetAt,
    limited: remainingPercent === 0,
  };
}

const QUOTA: ModelQuotaProgressEntry[] = [
  row("hy4.1-flash", 100, null),
  row("deepseek-v4.1-flash", 30, RESET),
  row("glm-5.3-flash", 0, RESET),
];

/** 线上真实返回的 5 条（含 3 个 HY 变体，此前全部被缩成 HY 4.1 / HY 4）。 */
const REAL_QUOTA: ModelQuotaProgressEntry[] = [
  row("hy4.1-flash", 90, RESET),
  row("deepseek-v4.1-flash", 100, null),
  row("glm-5.3-flash", 100, null),
  row("hy4.1flashctrl", 100, null),
  row("hy4flash-exp", 100, null),
];

describe("formatQuotaModelShort：卡面模型简写", () => {
  it("已知品牌映射短名，保留 Flash / Ctrl / Exp 变体差异（不再都缩成 HY）", () => {
    expect(formatQuotaModelShort("deepseek-v4.1-flash")).toBe("DS V4.1 Flash");
    expect(formatQuotaModelShort("deepseek-v4.1-flash-paid")).toBe("DS V4.1 Flash");
    expect(formatQuotaModelShort("hy4.1-flash")).toBe("HY 4.1 Flash");
    expect(formatQuotaModelShort("hy4.1flashctrl")).toBe("HY 4.1 Flash Ctrl");
    expect(formatQuotaModelShort("hy4flash-exp")).toBe("HY 4 Flash Exp");
    expect(formatQuotaModelShort("glm-5.3-flash")).toBe("GLM 5.3 Flash");
    expect(formatQuotaModelShort("kimi-k3.2-flash")).toBe("Kimi K3.2 Flash");
    expect(formatQuotaModelShort("minimax-m4")).toBe("MiniMax M4");
    expect(formatQuotaModelShort("gpt-4o-mini")).toBe("GPT 4o Mini");
    // 三个 HY 变体互不相同
    const variants = ["hy4.1-flash", "hy4.1flashctrl", "hy4flash-exp"].map(
      formatQuotaModelShort,
    );
    expect(new Set(variants).size).toBe(3);
  });

  it("Claude 用子系列当短名，日期戳与 4-5 版本分隔归一", () => {
    expect(formatQuotaModelShort("claude-sonnet-4-5-20250929")).toBe("Sonnet 4.5");
    expect(formatQuotaModelShort("claude-opus-4-1-20250805")).toBe("Opus 4.1");
    expect(formatQuotaModelShort("claude-3-5-sonnet-20241022")).toBe("Sonnet 3.5");
  });

  it("未知品牌不误认：按词段格式化原名，超 18 字符截断加省略号", () => {
    expect(formatQuotaModelShort("hybrid-x")).toBe("Hybrid X");
    expect(formatQuotaModelShort("some-very-long-model-name-flash")).toBe(
      "Some Very Long Mo…",
    );
    expect(formatQuotaModelShort("some-very-long-model-name-flash").length).toBe(18);
    expect(formatQuotaModelShort("")).toBe("未知");
    expect(formatQuotaModelShort("unknown")).toBe("未知");
    expect(formatQuotaModelShort(null)).toBe("未知");
    expect(formatQuotaModelShort("paid")).toBe("未知");
  });
});

describe("quotaTierOf：按剩余百分比分四档颜色", () => {
  it("边界：≥50 充足、20–49 偏少、1–19 告急、≤0 用完", () => {
    expect(quotaTierOf(100)).toBe("plenty");
    expect(quotaTierOf(50)).toBe("plenty");
    expect(quotaTierOf(49)).toBe("low");
    expect(quotaTierOf(20)).toBe("low");
    expect(quotaTierOf(19)).toBe("critical");
    expect(quotaTierOf(1)).toBe("critical");
    expect(quotaTierOf(0)).toBe("empty");
    expect(quotaTierOf(-5)).toBe("empty");
  });

  it("渲染：四档颜色互不相同、逐级更醒目（中灰 → 浅橙 → 实橙 → 实红）", () => {
    const html = renderToStaticMarkup(
      createElement(ModelQuotaSummary, {
        quota: [
          row("m-plenty", 80, null),
          row("m-low", 30, null),
          row("m-critical", 10, null),
          row("m-empty", 0, RESET),
        ],
        now: NOW,
      }),
    );
    expect(html.match(/bg-muted text-muted-foreground/g)?.length).toBe(1);
    expect(html.match(/bg-warning-soft font-medium text-warning/g)?.length).toBe(1);
    expect(html.match(/bg-warning font-semibold text-background/g)?.length).toBe(1);
    expect(html.match(/bg-danger font-semibold text-background/g)?.length).toBe(1);
    // 只有 0% 才附加「重置时刻」文本
    expect(html.match(/重置<\/span>/g)?.length).toBe(1);
  });
});

describe("quotaKindOf：免费 / 付费额度区分", () => {
  it("带 paid 词段算付费，其余算免费；不误判 unpaid 之类", () => {
    expect(quotaKindOf("hy4.1-flash")).toBe("free");
    expect(quotaKindOf("hy4.1flashctrl")).toBe("free");
    expect(quotaKindOf("hy4.1-flash-paid")).toBe("paid");
    expect(quotaKindOf("deepseek-v4.1-flash-paid")).toBe("paid");
    expect(quotaKindOf("paid-model")).toBe("paid");
    expect(quotaKindOf("unpaid-x")).toBe("free");
    expect(quotaKindOf("")).toBe("free");
    expect(quotaKindOf(null)).toBe("free");
    expect(quotaKindLabel("free")).toBe("免费");
    expect(quotaKindLabel("paid")).toBe("付费");
  });
});

describe("sortQuotaModels / quotaTooltipText", () => {
  it("按剩余百分比升序（用完的排最前），同百分比按模型名", () => {
    expect(sortQuotaModels(QUOTA).map((item) => item.model)).toEqual([
      "glm-5.3-flash",
      "deepseek-v4.1-flash",
      "hy4.1-flash",
    ]);
    const same = [row("b-model", 50, null), row("a-model", 50, null)];
    expect(sortQuotaModels(same).map((item) => item.model)).toEqual(["a-model", "b-model"]);
    expect(sortQuotaModels(undefined)).toEqual([]);
  });

  it("tooltip：完整模型 ID + 剩余百分比 + 免费/付费额度 + 0% 时的重置时刻", () => {
    const text = quotaTooltipText(QUOTA, NOW);
    expect(text).toContain(
      `glm-5.3-flash 剩余 0% · ${formatRateLimitClock(RESET, NOW)} 重置（免费额度）`,
    );
    expect(text).toContain("deepseek-v4.1-flash 剩余 30%（免费额度）");
    expect(text).toContain("hy4.1-flash 剩余 100%（免费额度）");
    // 剩余 >0 的模型即便有 resetAt 也不叫「重置」
    expect(text).not.toContain("deepseek-v4.1-flash 剩余 30% ·");

    const paid = quotaTooltipText([row("glm-5.3-flash-paid", 50, null)], NOW);
    expect(paid).toBe("glm-5.3-flash-paid 剩余 50%（付费额度）");
  });
});

describe("ModelQuotaSummary 渲染", () => {
  it("空额度不渲染任何内容", () => {
    expect(
      renderToStaticMarkup(createElement(ModelQuotaSummary, { quota: undefined, now: NOW })),
    ).toBe("");
    expect(
      renderToStaticMarkup(createElement(ModelQuotaSummary, { quota: [], now: NOW })),
    ).toBe("");
  });

  it("常规卡：逐模型显示简写 + 免费/付费标签 + 剩余百分比；仅剩余 0% 标红并显示重置时刻", () => {
    const html = renderToStaticMarkup(
      createElement(ModelQuotaSummary, { quota: QUOTA, now: NOW }),
    );
    expect(html).toContain("模型额度");
    expect(html).toContain("HY 4.1 Flash");
    expect(html).toContain("DS V4.1 Flash");
    expect(html).toContain("GLM 5.3 Flash");
    expect(html.match(/>免费</g)?.length).toBe(3);
    expect(html).toContain(`GLM 5.3 Flash`);
    expect(html).toContain(`· ${formatRateLimitClock(RESET, NOW)} 重置`);
    // 完整模型 ID 与额度类型仍保留在 title（tooltip）里
    expect(html).toContain("glm-5.3-flash 剩余 0%");
    expect(html).toContain("免费额度");
    // 只有剩余 0% 的模型在可见文本里带「重置」；0% 用最高档实红配色（title 属性另含全部明细）
    expect(html.match(/重置<\/span>/g)?.length).toBe(1);
    expect(html.match(/bg-danger font-semibold text-background/g)?.length).toBe(1);
  });

  it("付费额度条目单独标「付费」，与免费条目可区分；各按自身百分比取色", () => {
    const html = renderToStaticMarkup(
      createElement(ModelQuotaSummary, {
        quota: [row("deepseek-v4.1-flash-paid", 50, null), row("deepseek-v4.1-flash", 30, null)],
        now: NOW,
      }),
    );
    expect(html.match(/>付费</g)?.length).toBe(1);
    expect(html.match(/>免费</g)?.length).toBe(1);
    expect(html).toContain("deepseek-v4.1-flash-paid 剩余 50%（付费额度）");
    // 同一模型名同时出现免费与付费两条，靠标签区分而不是混为一条
    expect(html.match(/DS V4\.1 Flash/g)?.length).toBe(2);
    // 50% 属「充足」中性档，30% 属「偏少」浅橙档
    expect(html.match(/bg-muted text-muted-foreground/g)?.length).toBe(1);
    expect(html.match(/bg-warning-soft font-medium text-warning/g)?.length).toBe(1);
  });

  it("紧凑卡：容器 flex-wrap 自动换行（不再 truncate 成一行省略号），真实 5 条变体各有其名", () => {
    const html = renderToStaticMarkup(
      createElement(ModelQuotaSummary, { quota: REAL_QUOTA, now: NOW, compact: true }),
    );
    expect(html).toContain("flex-wrap");
    expect(html).not.toContain("truncate");
    expect(html).not.toContain("…");
    expect(html).toContain("HY 4.1 Flash");
    expect(html).toContain("HY 4.1 Flash Ctrl");
    expect(html).toContain("HY 4 Flash Exp");
    expect(html).toContain("DS V4.1 Flash");
    expect(html).toContain("GLM 5.3 Flash");
    // 5 条都是免费额度标签；90% / 100% 都显示
    expect(html.match(/>免费</g)?.length).toBe(5);
    expect(html).toContain("90%");
    // 紧凑卡可见区域不写「重置」，完整明细在 title 里
    expect(html).not.toContain("重置</span>");
    expect(html).toContain("glm-5.3-flash 剩余 100%（免费额度）");
  });

  it("紧凑卡：剩余 0% 用最高档实红配色、剩余 40% 用浅橙档", () => {
    const html = renderToStaticMarkup(
      createElement(ModelQuotaSummary, {
        quota: [row("glm-5.3-flash", 0, RESET), row("deepseek-v4.1-flash", 40, null)],
        now: NOW,
        compact: true,
      }),
    );
    expect(html).toContain("bg-danger font-semibold text-background");
    expect(html).toContain("bg-warning-soft font-medium text-warning");
    expect(html).toContain("0%");
  });
});
