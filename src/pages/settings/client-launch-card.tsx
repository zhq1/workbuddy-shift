import { useEffect, useState } from "react";
import { toast } from "sonner";
import { Switch } from "@/components/ui/switch";
import * as api from "@/lib/api";
import type { ClientLaunchConfig } from "@/lib/types";

import { SettingsFieldRow, SettingsGroup } from "./rows";

/**
 * 本地定制：切换产品/账号时是否启动官方客户端。
 *
 * 开启（默认）：关闭客户端 → 写凭据 → 不启动；已运行的客户端会被关闭后写入新凭据，
 * 由使用者自行打开。关闭：恢复作者原逻辑（关闭 → 写凭据 → 启动）。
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

  async function onToggle(noLaunch: boolean) {
    if (!cfg || busy) return;
    const previous = cfg;
    setCfg({ ...cfg, no_launch: noLaunch });
    setBusy(true);
    try {
      setCfg(await api.saveClientLaunchConfig({ ...cfg, no_launch: noLaunch }));
      toast.success(noLaunch ? "已开启：切换产品不启动客户端" : "已关闭：恢复自动启动客户端");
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
          onCheckedChange={(v) => void onToggle(v)}
          aria-label="切换产品时不启动客户端"
        />
      </SettingsFieldRow>
    </SettingsGroup>
  );
}
