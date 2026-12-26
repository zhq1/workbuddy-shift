import { beforeEach, describe, expect, it, vi } from "vitest";

import type { AccountMeta, Session, SwitchResult } from "@/lib/types";

import { notifySwitchResult } from "./result-notice";

const toastMock = vi.hoisted(() => ({
  success: vi.fn(),
  warning: vi.fn(),
  error: vi.fn(),
  info: vi.fn(),
}));

vi.mock("sonner", () => ({ toast: toastMock }));

const account = { id: "acc-target", uid: "uid-target", nickname: "目标账号" } as AccountMeta;

function notify(result: Partial<SwitchResult>) {
  notifySwitchResult({
    result: { ok: true, account: "acc-target", backup: null, ...result },
    account,
    sessions: [] as Session[],
    syncGroups: [],
    requestedCopy: false,
    requestedSync: false,
  });
}

describe("notifySwitchResult：切换前退出并重新登录（本地定制）", () => {
  beforeEach(() => {
    for (const fn of Object.values(toastMock)) fn.mockReset();
  });

  it("默认档取回老凭据并吊销新凭据，提示目标账户手动登录", () => {
    notify({ needsRelogin: true, reloginAccount: "新切入账户", reloginMode: "reclaim_clear" });
    expect(toastMock.success).toHaveBeenCalledTimes(1);
    const [title, opts] = toastMock.success.mock.calls[0] as [string, { description?: string }];
    expect(title).toContain("已退出原账户");
    expect(title).toContain("新切入账户");
    expect(opts.description).toContain("需要登录客户端");
    expect(opts.description).toContain("已取回老账户客户端凭据到 Shift");
    expect(opts.description).toContain("已清退官方认证文件中的新账户凭据");
    expect(opts.description).toContain("可读取凭据获取积分");
    expect(opts.description).not.toContain("已重启为目标账号");
  });

  it("吊销老凭据档提示已吊销老账户并清退新账户凭据", () => {
    notify({ needsRelogin: true, reloginAccount: "新切入账户", reloginMode: "kill_clear" });
    const [, opts] = toastMock.success.mock.calls[0] as [string, { description?: string }];
    expect(opts.description).toContain("已吊销老账户客户端凭据");
    expect(opts.description).toContain("已清退官方认证文件中的新账户凭据");
    expect(opts.description).toContain("可读取凭据获取积分");
  });

  it("自动点击档提示手动点击官方退出登录", () => {
    notify({ needsRelogin: true, reloginAccount: "新切入账户", reloginMode: "click_logout" });
    const [, opts] = toastMock.success.mock.calls[0] as [string, { description?: string }];
    expect(opts.description).toContain("需要登录客户端");
    expect(opts.description).toContain("请在官方客户端手动点击");
  });

  it("自动点击退出按钮成功时提示已调用官方退出按钮", () => {
    notify({
      needsRelogin: true,
      reloginAccount: "新切入账户",
      clientLogoutClicked: true,
    });
    const [, opts] = toastMock.success.mock.calls[0] as [string, { description?: string }];
    expect(opts.description).toContain("已调用官方客户端退出按钮");
    expect(opts.description).toContain("需要登录客户端");
  });

  it("自动退出失败时展示可读原因并要求手动退出", () => {
    notify({
      needsRelogin: true,
      clientLogoutClicked: false,
      clientLogoutError: "未找到退出登录按钮",
    });
    const [, opts] = toastMock.success.mock.calls[0] as [string, { description?: string }];
    expect(opts.description).toContain("未找到退出登录按钮");
    expect(opts.description).toContain("手动点击");
  });

  it("重新登录提示保留会话复制等操作摘要", () => {
    notify({
      needsRelogin: true,
      sessionCopy: {
        copied: [{ id: "s1", newId: "s1-copy", groupId: "g1", backup: null }],
        alreadyLinked: [],
        errors: [],
      },
    });
    const [, opts] = toastMock.success.mock.calls[0] as [string, { description?: string }];
    expect(opts.description).toContain("已复制 1 个会话");
    expect(opts.description).toContain("需要登录客户端");
  });

  it("未开启退出开关时保持原版成功文案", () => {
    notify({});
    const [title, opts] = toastMock.success.mock.calls[0] as [string, { description?: string }];
    expect(title).toBe("已切换至「目标账号」");
    expect(opts.description).toContain("已重启为目标账号");
  });
});
