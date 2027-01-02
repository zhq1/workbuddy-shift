import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { ModelQuotaProgressEntry } from "@/lib/types";

import { formatRateLimitClock } from "./formatters";
import { ModelQuotaSummary, quotaTooltipText, sortQuotaModels } from "./model-quota";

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

  it("tooltip：剩余 0% 且 resetAt 未过期附重置时刻；其余只写百分比", () => {
    const text = quotaTooltipText(QUOTA, NOW);
    expect(text).toContain(
      `glm-5.3-flash 剩余 0% · ${formatRateLimitClock(RESET, NOW)} 重置`,
    );
    expect(text).toContain("deepseek-v4.1-flash 剩余 30%");
    expect(text).toContain("hy4.1-flash 剩余 100%");
    // 剩余 >0 的模型即便有 resetAt 也不叫「重置」
    expect(text).not.toContain("deepseek-v4.1-flash 剩余 30% ·");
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

  it("常规卡：逐模型显示剩余百分比；仅剩余 0% 标红并显示重置时刻", () => {
    const html = renderToStaticMarkup(
      createElement(ModelQuotaSummary, { quota: QUOTA, now: NOW }),
    );
    expect(html).toContain("模型额度");
    expect(html).toContain("hy4.1-flash 100%");
    expect(html).toContain("deepseek-v4.1-flash 30%");
    expect(html).toContain(
      `glm-5.3-flash 0% · ${formatRateLimitClock(RESET, NOW)} 重置`,
    );
    // 只有剩余 0% 的模型在可见文本里带「重置」与 danger 配色（title 属性另含全部明细）
    expect(html.match(/重置<\/span>/g)?.length).toBe(1);
    expect(html.match(/bg-danger-soft/g)?.length).toBe(1);
  });

  it("紧凑卡：只显示一行百分比汇总，明细进 title", () => {
    const html = renderToStaticMarkup(
      createElement(ModelQuotaSummary, { quota: QUOTA, now: NOW, compact: true }),
    );
    expect(html).toContain("模型额度");
    expect(html).toContain("0% · 30% · 100%");
    expect(html).toContain("glm-5.3-flash 剩余 0%");
  });
});
