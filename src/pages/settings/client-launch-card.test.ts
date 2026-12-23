import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { ClientLaunchCard, mergeClientLaunchConfig } from "./client-launch-card";

/**
 * 本地定制「客户端启动」双开关的静态渲染与合并逻辑。
 * 环境为 node + renderToStaticMarkup（无 jsdom），因此只断言渲染出的两个开关
 * 与纯函数合并结果；点击/保存/失败回滚由交互层实现，见 onToggle。
 */
describe("ClientLaunchCard 双开关", () => {
  it("渲染两个独立开关，默认自动打开客户端 + 默认退出重登", () => {
    const html = renderToStaticMarkup(createElement(ClientLaunchCard));
    expect(html).toContain('aria-label="切换产品后自动打开客户端"');
    expect(html).toContain('aria-label="切换产品后自动退出账户并重新登录"');
    expect(html).toContain("切换产品后自动退出账户并重新登录");
    expect(html).toContain('id="client-launch-no-launch"');
    expect(html).toContain('id="client-launch-logout-on-switch"');
    expect(html).toContain('aria-checked="true"');
  });

  it("本地定制徽标与高亮独立区分，文案含重新登录口径", () => {
    const html = renderToStaticMarkup(createElement(ClientLaunchCard));
    expect(html).toContain('data-local-custom="true"');
    expect(html).toContain("本地定制");
    expect(html).toContain("local-custom-card");
    expect(html).toContain("重新登录");
    expect(html).not.toContain("再交割新账户凭据");
  });

  it("合并单项改动保留另一字段", () => {
    const base = { no_launch: true, logout_on_switch: false };
    expect(mergeClientLaunchConfig(base, { logout_on_switch: true })).toEqual({
      no_launch: true,
      logout_on_switch: true,
    });
    expect(mergeClientLaunchConfig(base, { no_launch: false })).toEqual({
      no_launch: false,
      logout_on_switch: false,
    });
    expect(base).toEqual({ no_launch: true, logout_on_switch: false });
  });
});
