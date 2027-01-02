# v0.10.26 发布说明

## 模型额度行：自动换行 + 免费/付费 + 变体细分

- **自动换行**：紧凑卡「模型额度」行由 `truncate` 单行截断改为 `flex-wrap` 小标签，模型多时自然折行，不再出现 `…` 吞掉后半段。
- **免费 / 付费区分**：每个标签带额度类型——普通模型标 `免费`，模型 ID 含 `paid` 词段（如 `-paid`）标 `付费`（warning 色）；tooltip 写「（免费额度）/（付费额度）」并保留完整模型 ID。
  - 实测官方 `/v2/chat/rate-limit/progress` 只返回免费额度条目，请求中的 `-paid` ID 会被忽略，因此当前可见条目均为「免费」；付费条目支持已就绪，官方接口日后返回即自动标注。
- **变体细分（不再都缩成 HY）**：
  - `hy4.1-flash` → `HY 4.1 Flash`
  - `hy4.1flashctrl` → `HY 4.1 Flash Ctrl`
  - `hy4flash-exp` → `HY 4 Flash Exp`
  - `deepseek-v4.1-flash` → `DS V4.1 Flash`、`glm-5.3-flash` → `GLM 5.3 Flash`、`kimi-k3.2-flash` → `Kimi K3.2 Flash`、`minimax-m4` → `MiniMax M4`、`gpt-4o-mini` → `GPT 4o Mini`；Claude 仍用子系列短名（`Sonnet 4.5`、`Opus 4.1`、`Sonnet 3.5`）。
  - 未知品牌按词段格式化保留原名，超 18 字符截断加 `…`；空 / `unknown` 显示「未知」。
- **口径不变**：仍只有剩余 0% 算用完并标红；常规卡 0% 附 `HH:MM 重置`，紧凑卡 0% 同样标红、重置时刻在 tooltip；额度查询频率与缓存未改。

## 证据

- `src/components/account-card/model-quota.test.tsx` 11/11；`src/components/account-card` 全量 11 文件 166/166 通过。
- `tsc --noEmit` 退出 0；ESLint 9 条既有 warn（未新增）；`check-structure` PASS。
