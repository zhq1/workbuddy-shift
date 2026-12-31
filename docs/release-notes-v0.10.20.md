# v0.10.20 发布说明

## 新增：凭据被吊销也能切换账户并同步数据（开关默认开启）

- **解决什么问题**：账号凭据被上游吊销（`owner=revoked`，需重新登录）后，切号前置闸原本直接拒绝（`续期已被上游拒绝`），既不能切过去也无法同步会话。
- **新开关位置**：设置 → 客户端启动 →「凭据被吊销也能切换账户并同步数据」，**默认开启**（`client_launch_config.json` 新增 `allow_revoked_switch`，缺省/非法值回退 `true`，旧配置自动按开启生效）。
- **开启后行为**：
  - 目标账号已吊销时允许切换并照常执行会话复制/同步/归档、界面设置同步、自动化任务同步；
  - **被吊销的旧凭据绝不写回官方客户端、绝不被用于续期**：认证文件走清退并写 `.logged-out`（`click_logout` 档也不替入凭据、不自动点退出，直接停在登录页）；刷新闸门 `gate_rt_request` 对 `revoked` 仍恒定阻断；
  - `revoked` 所有权记录保持粘性（不会被写成 `official_client / needs_client_login`，只有 OAuth 重登能清除）；
  - 结果提示专属文案：已切换并同步、凭据已清退，请在打开的客户端中重新登录该账户。
- **关闭后行为**：恢复原行为，被吊销账号的切换仍被前置闸直接拒绝。

## 边界（未改变的阻断）

- 只读设备、`response_unknown`、`handoff_pending`、`generation_mismatch`、迁移确认中、所有权状态文件不可用等阻断不受本开关影响。

## 证据

- Rust 新增 3 项定向单测：配置默认/非法值/字段独立；前置闸只放行 `revoked` + 刷新闸门仍阻断 + 吊销粘性（`note_client_login_pending` 不覆盖 `revoked`）；凭据处置策略矩阵 `resolve_target_credential_action`（吊销放行恒清退 / 重登档清退 / off 档快照或写回）。
- 前端新增 5 项：设置卡新开关渲染与字段独立合并、吊销结果提示 4 个分支。
- 门禁 7 项（structure / command-routes / api-contract / rust-locks / companion-contract / rt-gate / versions）通过；`tsc`、ESLint（9 条既有 warn = 棘轮上限）、`clippy`、`rustfmt` 通过。
