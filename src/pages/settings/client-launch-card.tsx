import { useEffect, useState } from "react";
import { toast } from "sonner";
import { LocalCustomBadge } from "@/components/local-custom-badge";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import * as api from "@/lib/api";
import type { ClientLaunchConfig, ReloginMode } from "@/lib/types";

import { SettingsFieldRow, SettingsGroup } from "./rows";

/** 下拉框四档：三种退出重登方式 + 关闭（保留原版行为）。 */
export type ReloginSelection = ReloginMode | "off";

export const RELOGIN_SELECTION_LABELS: Record<ReloginSelection, string> = {
  reclaim_clear: "退出客户端，取回老凭据并吊销新凭据（默认）",
  kill_clear: "退出客户端，吊销老账户客户端凭据",
  click_logout: "点击退出老账户客户端，同步后新账户再点击退出",
  off: "关闭（保留原版，切回免重登）",
};

export const RELOGIN_SELECTION_DESCRIPTIONS: Record<ReloginSelection, string> = {
  reclaim_clear:
    "先强退老客户端并把老账户的客户端凭据取回到 Shift（老账户由本机持有、可续期）；默认勾选全部未同步会话；确认后后台同步两个账户的会话，随后吊销新账户凭据（官方认证文件清空并写 .logged-out，账号库保留只读副本，可读取凭据获取积分），打开客户端让用户手动登录。不依赖辅助功能授权，不受「切换产品后自动打开客户端」控制；登录后卡片显示「已被客户端占用」，凭据只读不可写。",
  kill_clear:
    "先强退老客户端并吊销老账户客户端凭据（老账户记已吊销，需重新 OAuth 登录）；默认勾选全部未同步会话；确认后后台同步两个账户的会话，随后吊销新账户凭据（账号库保留只读副本，可读取凭据获取积分），打开客户端让用户手动登录。不依赖辅助功能授权，不受「切换产品后自动打开客户端」控制。",
  click_logout:
    "先强退老客户端并吊销老账户客户端凭据；默认勾选全部未同步会话；确认后后台同步两个账户的会话，将新账户凭据写入并启动客户端，等稳定后自动点左下角账户入口 →「退出登录」→ 确认弹窗（需 macOS 辅助功能授权 / Windows UIAutomation），随后等用户自己登录。不受「切换产品后自动打开客户端」控制；登录成功后凭据只读不可写。",
  off: "保留上游原版行为：切走时保存登录态快照、切回免重登，不主动退出账户；是否打开客户端受「切换产品后自动打开客户端」控制。",
};

/** 纯函数：合并单项改动，保留其余字段；供单测直接覆盖字段独立性。 */
export function mergeClientLaunchConfig(
  cfg: ClientLaunchConfig,
  patch: Partial<ClientLaunchConfig>,
): ClientLaunchConfig {
  return { ...cfg, ...patch };
}

/** 配置 → 下拉框选中值（向后兼容缺少 relogin_mode 的旧配置，回落到新默认）。 */
export function reloginSelectionOf(cfg?: Partial<ClientLaunchConfig> | null): ReloginSelection {
  if (cfg && cfg.logout_on_switch === false) return "off";
  const mode = cfg?.relogin_mode;
  return mode === "kill_clear" || mode === "click_logout" ? mode : "reclaim_clear";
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
 * - 自动打开客户端（`no_launch=false`，默认）：仅控制 `off` 档是否拉起官方客户端。
 * - 退出重登方式（下拉框，默认「取回老凭据并吊销新凭据」）：
 *   - `reclaim_clear`：先关老进程 → 取回老账户 live 明文凭据到 Shift → 默认勾选未同步会话 → 同步两账户会话 → 吊销新账户凭据（账号库只读可查积分）→ 打开客户端手动登录；
 *   - `kill_clear`：先关老进程 → 吊销老账户凭据 → 默认勾选未同步会话 → 同步两账户会话 → 吊销新账户凭据 → 打开客户端手动登录；
 *   - `click_logout`：先关老进程 → 默认勾选未同步会话 → 同步两账户会话 → 写入新账户凭据并打开客户端 → 自动点击官方「退出登录」→ 等用户手动登录；
 *   - `off`：保留原版行为（存快照、切回免重登），是否打开客户端受上方开关控制。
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
        description="仅对「关闭（保留原版）」生效：开启时切号后自动拉起官方客户端；关闭则仅完成切换与状态刷新，不自动打开。两种退出重登档为保证手动登录，始终会打开客户端。"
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
      <SettingsFieldRow
        label="凭据被吊销也能切换账户并同步数据"
        description="默认开启。开启后，凭据已被吊销（仍需重新登录）的账号也能切换过去并照常同步会话、设置与定时任务；被吊销的旧凭据不会被写回官方客户端、也不会被用于续期，切过去后官方认证文件已清退并打开客户端停在登录页，等你自己重新登录。关闭后吊销账号的切换会被直接阻止。"
        htmlFor="client-launch-allow-revoked-switch"
        operational
      >
        <Switch
          id="client-launch-allow-revoked-switch"
          checked={cfg?.allow_revoked_switch ?? true}
          disabled={busy || !cfg}
          onCheckedChange={(v) =>
            void onToggle(
              { allow_revoked_switch: v },
              v ? "已开启：凭据被吊销也能切换账户并同步数据" : "已关闭：凭据被吊销的账号将无法切换",
            )
          }
          aria-label="凭据被吊销也能切换账户并同步数据"
        />
      </SettingsFieldRow>
      <SettingsFieldRow
        label="凭据被吊销也能只读查询面板数据"
        description="默认开启。吊销的只是 refresh token，access token 在服务端往往仍有效（签到能成功就是证据）；开启后账号卡对吊销账号照常发起并展示只读查询结果：积分余额、套餐周期重置时间、官方请求用量明细（每模型统计），「需重新登录」提示仍保留。不做 token 轮换，「立即续期」仍按吊销拒绝。模型限流恢复时间来自客户端 429 事件台账，与本开关无关。关闭后吊销账号回到只显示「需重新登录」的旧行为。"
        htmlFor="client-launch-allow-revoked-readonly"
        operational
      >
        <Switch
          id="client-launch-allow-revoked-readonly"
          checked={cfg?.allow_revoked_readonly_query ?? true}
          disabled={busy || !cfg}
          onCheckedChange={(v) =>
            void onToggle(
              { allow_revoked_readonly_query: v },
              v ? "已开启：凭据被吊销也能只读查询面板数据" : "已关闭：吊销账号不再查询面板数据",
            )
          }
          aria-label="凭据被吊销也能只读查询面板数据"
        />
      </SettingsFieldRow>
    </SettingsGroup>
  );
}
