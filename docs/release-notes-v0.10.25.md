# v0.10.25 发布说明

## 模型剩余额度行显示模型简写

- **卡面更短、一眼可辨**：账号卡「模型额度」行的模型名改用简写，不再显示完整模型 ID。常规卡逐模型标签与紧凑卡一行汇总都生效：
  - `deepseek-v4.1-flash` → `DS V4.1`
  - `hy4.1-flash` / `hy4.1flashctrl` → `HY 4.1`
  - `hy4flash-exp` → `HY 4`
  - `glm-5.3-flash` → `GLM 5.3`
  - `kimi-k3.2-flash` → `Kimi K3.2`
  - `minimax-m4` → `MiniMax M4`
  - `gpt-4o-mini` → `GPT 4o Mini`
  - `claude-sonnet-4-5-20250929` → `Sonnet 4.5`，`claude-3-5-sonnet-20241022` → `Sonnet 3.5`
- **规则**：去掉 `flash` / `flashctrl` / `paid` / `free` / `exp` / `ctrl` / `preview` 等与额度状态无关的后缀与 `-YYYYMMDD` 日期戳（含 `hy4.1flashctrl` 这类粘连写法）；已知品牌映射为短名；版本分隔归一（`4-5` → `4.5`、`4-5-…` 空格化）；未知品牌保留清理后的原名，超过 12 字符截断并加 `…`；空或 `unknown` 显示「未知」。
- **不丢真名**：悬浮提示（title）仍列出完整模型 ID 与「剩余 X% · 重置时刻」；仅剩余 0% 才算用完并标红。
- **边界不变**：本次只改展示层，官方额度查询频率、缓存、剩余 0% 判定与限额合并逻辑均未改动。

## 证据

- 前端：`account-card/model-quota` 8/8（新增 3 组简写矩阵：品牌/后缀、Claude 命名、未知品牌与空值）；连同 `signals/model-quota`、`rate-limit-chip` 共 29/29 通过。
- `tsc --noEmit` 退出 0；ESLint 9 条既有 warn（未新增）；`check-structure`、`check-versions` PASS。
