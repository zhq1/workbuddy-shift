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

const account = { id: "acc-revoked", uid: "uid-revoked", nickname: "已吊销账号" } as AccountMeta;

function notify(result: Partial<SwitchResult>) {
  notifySwitchResult({
    result: { ok: true, account: "acc-revoked", backup: null, ...result },
    account,
    sessions: [] as Session[],
    syncGroups: [],
    requestedCopy: false,
    requestedSync: false,
  });
}

describe("notifySwitchResult：凭据被吊销也能切换账户并同步数据（本地定制）", () => {
  beforeEach(() => {
    for (const fn of Object.values(toastMock)) fn.mockReset();
  });

  it("目标已吊销：提示已切换但需重新登录，且不出现「已退出原账户」", () => {
    notify({
      needsRelogin: true,
      reloginAccount: "已吊销账号",
      revokedTargetSwitch: true,
    });
    expect(toastMock.success).toHaveBeenCalledTimes(1);
    const [title, opts] = toastMock.success.mock.calls[0] as [string, { description?: string }];
    expect(title).toContain("已切换至");
    expect(title).toContain("已吊销账号");
    expect(title).toContain("凭据已吊销");
    expect(title).toContain("需重新登录");
    expect(title).not.toContain("已退出原账户");
    expect(opts.description).toContain("凭据已被吊销");
    expect(opts.description).toContain("已清退官方认证文件中的该账户凭据");
    expect(opts.description).toContain("不写回");
    expect(opts.description).toContain("不续期");
    expect(opts.description).toContain("请在官方客户端中重新登录该账户");
  });

  it("带同步计数：吊销提示后追加会话同步摘要，不丢数据同步结果", () => {
    notify({
      needsRelogin: true,
      reloginAccount: "已吊销账号",
      revokedTargetSwitch: true,
      sessionSync: {
        synced: [
          {
            groupId: "g1",
            status: "synced",
            verdict: "fastForward",
            mode: "fastForward",
            sourceSessionId: "s1",
            targetSessionId: "t1",
            recordCount: { source: 3, targetBefore: 1, target: 3 },
            updatedAt: 1_700_000_000_000,
            backup: null,
            backupManifest: null,
            message: "",
          },
        ],
        skipped: [],
        errors: [],
        notAttempted: [],
      },
    });
    const [, opts] = toastMock.success.mock.calls[0] as [string, { description?: string }];
    expect(opts.description).toContain("凭据已被吊销");
    expect(opts.description).toContain("已同步 1 个会话");
  });

  it("未设置 reloginAccount 时回落到当前账号昵称", () => {
    notify({ needsRelogin: true, revokedTargetSwitch: true });
    const [title] = toastMock.success.mock.calls[0] as [string, { description?: string }];
    expect(title).toContain("已吊销账号");
  });

  it("非吊销的既有重登档不受影响（仍提示原账户已退出）", () => {
    notify({ needsRelogin: true, reloginAccount: "普通账号", reloginMode: "reclaim_clear" });
    const [title, opts] = toastMock.success.mock.calls[0] as [string, { description?: string }];
    expect(title).toContain("已退出原账户");
    expect(opts.description).not.toContain("凭据已被吊销");
  });
});
