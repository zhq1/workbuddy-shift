import { useEffect, useState } from "react";
import { toast } from "sonner";
import { LocalCustomBadge } from "@/components/local-custom-badge";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import * as api from "@/lib/api";
import type { ClientLaunchConfig, ReloginMode } from "@/lib/types";

import { SettingsFieldRow, SettingsGroup } from "./rows";

/** 下拉框三档：两种退出重登方式 + 关闭（保留原版行为）。 */
export type ReloginSelection = Exclude<ReloginMode, never> | "off";

export const RELOGIN_SELECTION_LABELS: Record<ReloginSelection, string> = {
  kill_clear: "强退客户端并清除凭据（默认）",
  click_logout: "自动点击官方退出登录",
  off: "关闭（保留原版，切回免重登）",
};

export const RELOGIN_SELECTION_DESCRIPTIONS: Record<ReloginSelection, string> = {
  kill_clear:
    "切换客户端稳定后强退客户端、清除新账户凭据并重新打开，让用户手动登录；不依赖辅助功能授权。登录后卡片显示「已被客户端占用」，凭据只读不可写。",
  click_logout:
    "替入新账户凭据并打开客户端后，自动点左下角账户入口 →「退出登录」→ 确认弹窗（需 macOS 辅助功能授权 / Windows UIAutomation）；失败时提示手动退出。",
  off: "保留上游原版行为：切走时保存登录态快照、切回免重登，不主动退出账户。",
};

/** 纯函数：合并单项改动，保留其余字段；供单测直接覆盖字段独立性。 */
export function mergeClientLaunchConfig(
  cfg: ClientLaunchConfig,
  patch: Partial<ClientLaunchConfig>,
): ClientLaunchConfig {
  return { ...cfg, ...patch };
}

/** 配置 → 下拉框选中值（向后兼容缺少 relogin_mode 的旧配置）。 */
export function reloginSelectionOf(cfg?: ClientLaunchConfig | null): ReloginSelection {
  if (cfg && !cfg.logout_on_switch) return "off";
  return cfg?.relogin_mode === "click_logout" ? "click_logout" : "kill_clear";
}

/** 下拉框选中值 → 配置补丁。 */
export function configFromReloginSelection(
  cfg: ClientLaunchConfig,
  selection: ReloginSelection,
): ClientLaunchConfig {
  if (selection === "off") return { ...cfg, logout_on_switch: false };
  return { ...cfg, logout_on_switch: true, relogin_mode: selection };
}

/**
 * 本地定制：切换产品/账号时的客户端启动与退出重登行为。
 *
 * - 自动打开客户端（`no_launch=false`，默认）：恢复作者原逻辑，切换后自动拉起官方客户端。
 * - 退出重登方式（下拉框，默认「强退客户端并清除凭据」）：
 *   - `kill_clear`：切换客户端稳定后强退客户端 → 清除新账户凭据 → 重开客户端让用户手动登录；
 *   - `click_logout`：调用官方客户端「退出登录」按钮并确认（需辅助功能授权）；
 *   - `off`：保留原版行为（存快照、切回免重登）。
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

  const selection = reloginSelectionOf(cfg);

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
        description={RELOGIN_SELECTION_DESCRIPTIONS[selection]}
        htmlFor="client-launch-relogin-mode"
        operational
      >
        <Select
          value={selection}
          disabled={busy || !cfg}
          onValueChange={(value) => {
            const next = value as ReloginSelection;
            void onToggle(
              configFromReloginSelection(cfg!, next),
              `已设置：${RELOGIN_SELECTION_LABELS[next]}`,
            );
          }}
        >
          <SelectTrigger id="client-launch-relogin-mode" className="w-[240px]" aria-label="切换产品后自动退出账户并重新登录">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {(Object.keys(RELOGIN_SELECTION_LABELS) as ReloginSelection[]).map((key) => (
              <SelectItem key={key} value={key}>
                {RELOGIN_SELECTION_LABELS[key]}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </SettingsFieldRow>
    </SettingsGroup>
  );
}
