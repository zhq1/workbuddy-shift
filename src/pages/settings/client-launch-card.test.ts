import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { ClientLaunchConfig } from "@/lib/types";

import {
  ClientLaunchCard,
  configFromReloginSelection,
  mergeClientLaunchConfig,
  reloginSelectionOf,
  RELOGIN_SELECTION_LABELS,
} from "./client-launch-card";

/**
 * 本地定制「客户端启动」开关 + 退出方式下拉框的静态渲染与纯函数映射。
 * 环境为 node + renderToStaticMarkup（无 jsdom），因此只断言渲染结果与纯函数；
 * 选择/保存/失败回滚由交互层实现，见 onToggle。
 */
describe("ClientLaunchCard 开关 + 退出方式下拉框", () => {
  it("渲染自动打开开关与退出方式下拉框，默认取回老凭据并吊销新凭据", () => {
    const html = renderToStaticMarkup(createElement(ClientLaunchCard));
    expect(html).toContain('aria-label="切换产品后自动打开客户端"');
    expect(html).toContain('aria-label="切换产品后自动退出账户并重新登录"');
    expect(html).toContain('id="client-launch-no-launch"');
    expect(html).toContain('id="client-launch-relogin-mode"');
    expect(html).toContain('aria-checked="true"');
    // 下拉选项由 Radix 在展开时渲染，静态 SSR 只断言默认选中的说明文案
    expect(html).toContain("取回到 Shift");
    expect(html).toContain("默认勾选全部未同步会话");
    expect(html).toContain("可读取凭据获取积分");
  });

  it("本地定制徽标与高亮独立区分，文案含重新登录口径", () => {
    const html = renderToStaticMarkup(createElement(ClientLaunchCard));
    expect(html).toContain('data-local-custom="true"');
    expect(html).toContain("本地定制");
    expect(html).toContain("local-custom-card");
    expect(html).toContain("重新登录");
    expect(html).not.toContain("再交割新账户凭据");
  });

  it("四档下拉选项文案齐全，默认档为 reclaim_clear", () => {
    expect(Object.keys(RELOGIN_SELECTION_LABELS)).toEqual([
      "reclaim_clear",
      "kill_clear",
      "click_logout",
      "off",
    ]);
    expect(RELOGIN_SELECTION_LABELS.reclaim_clear).toContain("默认");
    expect(RELOGIN_SELECTION_LABELS.reclaim_clear).toContain("取回老凭据");
    expect(RELOGIN_SELECTION_LABELS.kill_clear).toContain("吊销老账户客户端凭据");
    expect(RELOGIN_SELECTION_LABELS.click_logout).toContain("点击退出老账户客户端");
    expect(RELOGIN_SELECTION_LABELS.off).toContain("关闭");
  });

  it("配置与下拉框选中值双向映射（含旧配置无 relogin_mode）", () => {
    const base: ClientLaunchConfig = {
      no_launch: false,
      logout_on_switch: true,
      relogin_mode: "reclaim_clear",
    };
    expect(reloginSelectionOf(base)).toBe("reclaim_clear");
    expect(reloginSelectionOf(null)).toBe("reclaim_clear");
    expect(reloginSelectionOf({ ...base, relogin_mode: "kill_clear" })).toBe("kill_clear");
    expect(reloginSelectionOf({ ...base, relogin_mode: "click_logout" })).toBe("click_logout");
    expect(reloginSelectionOf({ ...base, logout_on_switch: false })).toBe("off");
    expect(reloginSelectionOf({ no_launch: false, logout_on_switch: true })).toBe("reclaim_clear");

    for (const mode of ["reclaim_clear", "kill_clear", "click_logout"] as const) {
      expect(configFromReloginSelection(base, mode)).toEqual({
        no_launch: false,
        logout_on_switch: true,
        relogin_mode: mode,
      });
    }
    expect(configFromReloginSelection(base, "off")).toEqual({
      no_launch: false,
      logout_on_switch: false,
      relogin_mode: "reclaim_clear",
    });
    expect(configFromReloginSelection({ ...base, logout_on_switch: false }, "kill_clear")).toEqual({
      ...base,
      relogin_mode: "kill_clear",
    });
  });

  it("合并单项改动保留另一字段", () => {
    const base: ClientLaunchConfig = {
      no_launch: true,
      logout_on_switch: false,
      relogin_mode: "kill_clear",
    };
    expect(mergeClientLaunchConfig(base, { logout_on_switch: true })).toEqual({
      no_launch: true,
      logout_on_switch: true,
      relogin_mode: "kill_clear",
    });
    expect(mergeClientLaunchConfig(base, { no_launch: false })).toEqual({
      no_launch: false,
      logout_on_switch: false,
      relogin_mode: "kill_clear",
    });
    expect(base).toEqual({
      no_launch: true,
      logout_on_switch: false,
      relogin_mode: "kill_clear",
    });
  });
  it("新开关：凭据被吊销也能切换账户并同步数据（默认开、独立字段、可保存）", () => {
    const html = renderToStaticMarkup(createElement(ClientLaunchCard));
    expect(html).toContain('id="client-launch-allow-revoked-switch"');
    expect(html).toContain('aria-label="凭据被吊销也能切换账户并同步数据"');
    expect(html).toContain("凭据被吊销也能切换账户并同步数据");
    expect(html).toContain("不会被写回");
    expect(html).toContain("续期");
    expect(html).toContain("重新登录");
    // 未加载配置时按默认 true 渲染（自动打开开关 + 本开关均为选中态）
    expect((html.match(/aria-checked="true"/g) ?? []).length).toBeGreaterThanOrEqual(2);

    const base: ClientLaunchConfig = {
      no_launch: false,
      logout_on_switch: true,
      relogin_mode: "reclaim_clear",
      allow_revoked_switch: true,
    };
    // 关闭开关：只改 allow_revoked_switch，不触碰其余字段
    expect(mergeClientLaunchConfig(base, { allow_revoked_switch: false })).toEqual({
      no_launch: false,
      logout_on_switch: true,
      relogin_mode: "reclaim_clear",
      allow_revoked_switch: false,
    });
    // 再打开恢复 true；改下拉框不影响 allow_revoked_switch
    expect(mergeClientLaunchConfig({ ...base, allow_revoked_switch: false }, { allow_revoked_switch: true }).allow_revoked_switch).toBe(true);
    expect(configFromReloginSelection(base, "off").allow_revoked_switch).toBe(true);
    expect(configFromReloginSelection(base, "click_logout").allow_revoked_switch).toBe(true);
    // 旧配置缺少字段也不影响其它映射
    expect(reloginSelectionOf({ no_launch: false, logout_on_switch: true })).toBe("reclaim_clear");
  });

  it("新开关：凭据被吊销也能只读查询面板数据（默认开、与切换开关相互独立）", () => {
    const html = renderToStaticMarkup(createElement(ClientLaunchCard));
    expect(html).toContain('id="client-launch-allow-revoked-readonly"');
    expect(html).toContain('aria-label="凭据被吊销也能只读查询面板数据"');
    expect(html).toContain("凭据被吊销也能只读查询面板数据");
    expect(html).toContain("只读查询");
    expect(html).toContain("官方请求用量明细");
    expect(html).toContain("立即续期");

    const base: ClientLaunchConfig = {
      no_launch: false,
      logout_on_switch: true,
      relogin_mode: "reclaim_clear",
      allow_revoked_switch: false,
      allow_revoked_readonly_query: true,
    };
    // 关闭只读查询开关：只改该字段，不动 allow_revoked_switch
    expect(mergeClientLaunchConfig(base, { allow_revoked_readonly_query: false })).toEqual({
      no_launch: false,
      logout_on_switch: true,
      relogin_mode: "reclaim_clear",
      allow_revoked_switch: false,
      allow_revoked_readonly_query: false,
    });
    // 打开切换开关不影响只读查询开关
    expect(
      mergeClientLaunchConfig(base, { allow_revoked_switch: true }).allow_revoked_readonly_query,
    ).toBe(true);
    // 四个字段可同时并存
    const all = mergeClientLaunchConfig(base, {
      allow_revoked_switch: true,
      allow_revoked_readonly_query: true,
      no_launch: true,
    });
    expect(all).toEqual({
      no_launch: true,
      logout_on_switch: true,
      relogin_mode: "reclaim_clear",
      allow_revoked_switch: true,
      allow_revoked_readonly_query: true,
    });
  });
});
