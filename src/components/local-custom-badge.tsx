/**
 * 本地定制功能徽标：把本仓库在作者原版之上新增/修改的功能与上游功能独立区分。
 *
 * 仅用于设置页与目录里的本地定制条目；样式由 `src/index.css` 的
 * `.local-custom-badge` / `.local-custom-card` / `.local-custom-toc-item` 提供，
 * 配色全部走语义 token，浅色与深色主题自动适配。
 */
export function LocalCustomBadge({ compact = false }: { compact?: boolean }) {
  return (
    <span
      data-local-custom="true"
      title="本地定制功能，非原作者实现"
      className="local-custom-badge"
    >
      {compact ? "定制" : "本地定制"}
    </span>
  );
}
