import { useEffect, useState } from "react";
import { toast } from "sonner";
import { LocalCustomBadge } from "@/components/local-custom-badge";
import { Switch } from "@/components/ui/switch";
import * as api from "@/lib/api";
import type { ClientLaunchConfig } from "@/lib/types";

import { SettingsFieldRow, SettingsGroup } from "./rows";

/** 纯函数：合并单项开关改动，保留另一字段；供单测直接覆盖双开关独立性。 */
export function mergeClientLaunchConfig(
  cfg: ClientLaunchConfig,
  patch: Partial<ClientLaunchConfig>,
): ClientLaunchConfig {
  return { ...cfg, ...patch };
}

/**
 * 本地定制：切换产品/账号时的客户端启动与退出重登行为。
 *
 * - 自动打开客户端（`no_launch=false`，默认）：恢复作者原逻辑，切换后自动拉起官方客户端。
 * - `logout_on_switch` 开启（默认开）：切换前先真正退出旧账户并刷新 Shift 状态，同时作废
 *   新旧账户的自动登录凭据（不交割新凭据），提示目标账户由使用者在官方客户端重新登录；
 *   是否打开客户端仍受「自动打开客户端」开关约束。关闭时保留原版行为（存快照、切回免重登）。
 *
 * 切换立即落盘并对后续切换生效；失败回滚并提示。仅本机、不进设置包。
 */
export function ClientLaunchCard() {
  const [cfg, setCfg] = useState<ClientLaunchConfig | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let cancelled = false;
    void api
      .getClientLaunchConfig()
      .then((config) => {
        if (!cancelled) setCfg(config);
      })
      .catch((e) => {
        if (!cancelled) toast.error("客户端启动设置加载失败", { description: api.asError(e) });
      });
    return () => {
      cancelled = true;
    };
  }, []);

  async function onToggle(patch: Partial<ClientLaunchConfig>, successText: string) {
    if (!cfg || busy) return;
    const previous = cfg;
    const next = mergeClientLaunchConfig(cfg, patch);
    setCfg(next);
    setBusy(true);
    try {
      setCfg(await api.saveClientLaunchConfig(next));
      toast.success(successText);
    } catch (e) {
      setCfg(previous);
      toast.error("客户端启动设置保存失败", { description: api.asError(e) });
    } finally {
      setBusy(false);
    }
  }

  return (
    <SettingsGroup id="settings-client-launch" title="客户端启动" badge={<LocalCustomBadge />}>
      <SettingsFieldRow
        label="切换产品后自动打开客户端"
        description="恢复作者原逻辑：切换后自动拉起官方客户端；关闭则仅完成退出与状态刷新，不自动打开。正在使用的客户端会先关闭。"
        htmlFor="client-launch-no-launch"
        operational
      >
        <Switch
          id="client-launch-no-launch"
          checked={!(cfg?.no_launch ?? false)}
          disabled={busy || !cfg}
          onCheckedChange={(v) =>
            void onToggle(
              { no_launch: !v },
              v ? "已开启：切换后自动打开客户端" : "已关闭：切换后不自动启动客户端",
            )
          }
          aria-label="切换产品后自动打开客户端"
        />
      </SettingsFieldRow>
      <SettingsFieldRow
        label="切换产品后自动退出账户并重新登录"
        description="默认开启：旧账户退出并标记需重新登录；会话同步照常；替入新账户凭据并打开客户端后，自动点左下角账户入口 →「退出登录」→ 确认弹窗「退出登录」（需 macOS 辅助功能授权）。提示「需要登录客户端」，由你亲自发起登录；凭据刷新后卡片显示「已被客户端占用」，此后凭据只读不可写。关闭则保留原版行为：存快照、切回免重登。"
        htmlFor="client-launch-logout-on-switch"
        operational
      >
        <Switch
          id="client-launch-logout-on-switch"
          checked={cfg?.logout_on_switch ?? true}
          disabled={busy || !cfg}
          onCheckedChange={(v) =>
            void onToggle(
              { logout_on_switch: v },
              v ? "已开启：切换后退出账户并等待重新登录" : "已关闭：保留旧账户登录态",
            )
          }
          aria-label="切换产品后自动退出账户并重新登录"
        />
      </SettingsFieldRow>
    </SettingsGroup>
  );
}
