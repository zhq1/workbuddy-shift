import { useEffect, useState } from "react";
import { toast } from "sonner";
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
 * 本地定制：切换产品/账号时的客户端启动与退出行为。
 *
 * - `no_launch` 开启（默认）：关闭客户端 → 写凭据 → 不启动；关闭则恢复作者原逻辑。
 * - `logout_on_switch` 开启（默认关）：切换前先写官方退出标记并作废旧账户登录态快照，
 *   再交割新账户凭据；切回旧账户须重新 OAuth。关闭时保留旧行为（切回免重登）。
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
    <SettingsGroup id="settings-client-launch" title="客户端启动">
      <SettingsFieldRow
        label="切换产品时不启动客户端"
        description="开启后仅写入账户凭据，不自动拉起官方客户端；关闭则恢复自动启动。正在使用的客户端会先关闭再写入凭据。"
        htmlFor="client-launch-no-launch"
        operational
      >
        <Switch
          id="client-launch-no-launch"
          checked={cfg?.no_launch ?? true}
          disabled={busy || !cfg}
          onCheckedChange={(v) =>
            void onToggle(
              { no_launch: v },
              v ? "已开启：切换产品不启动客户端" : "已关闭：恢复自动启动客户端",
            )
          }
          aria-label="切换产品时不启动客户端"
        />
      </SettingsFieldRow>
      <SettingsFieldRow
        label="切换产品时退出对应客户端账户"
        description="开启后切换账户前先让官方客户端退出当前登录账户（写退出标记并作废登录态），再交割新账户凭据；切回旧账户须重新登录。关闭则保留旧账户登录态，切回免重登。"
        htmlFor="client-launch-logout-on-switch"
        operational
      >
        <Switch
          id="client-launch-logout-on-switch"
          checked={cfg?.logout_on_switch ?? false}
          disabled={busy || !cfg}
          onCheckedChange={(v) =>
            void onToggle(
              { logout_on_switch: v },
              v ? "已开启：切换前退出当前客户端账户" : "已关闭：保留旧账户登录态",
            )
          }
          aria-label="切换产品时退出对应客户端账户"
        />
      </SettingsFieldRow>
    </SettingsGroup>
  );
}
