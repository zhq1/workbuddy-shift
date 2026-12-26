# v0.10.18 发布说明

## 核心：合入上游 `magicapple123/workbuddy-shift` 最新源码（21 个提交，基线 `99a1a56` → `515dba6`），完整保留本地定制

- 上游新增：登录页准备恢复辅助（WorkBuddy / CodeBuddy IDE）、owner v2 只读影子模式、关联会话 `needsConfirm` 与状态翻转修复、IDE 会话幽灵组过滤、认证文件 `refreshExpiresAt` / 国际版 5.13.4 登录态迁移、IDE 5.x 更名适配、更新清单代理并行兜底、Windows 进程识别与保留文件名修复、CI Rust 1.101 clippy 适配等。
- 本地定制全部保留：四档退出重登下拉框、账号卡片「已被客户端占用」只读态、本地定制高亮与黑块修复、自有更新源与签名、上游同步 workflow、CI 门禁登记。

## 关键回归保证：选「关闭（保留原版，切回免重登）」= 上游最新执行流程

- 上方「切换产品后自动打开客户端」保持默认开启 + 下拉框选 `off` 时，`client_launch_config.json` 为 `logout_on_switch=false`，切换完全走上游最新源码：不提前关老进程、不默认勾选全部未同步会话、走登录态快照/凭据写回、由上游启动逻辑拉起客户端。
- 仅当用户显式选择三档自定义模式（`reclaim_clear` / `kill_clear` / `click_logout`）或关闭上方自动打开开关时，才启用本地定制流程。
- 四档逻辑不变：`reclaim_clear` 默认取回老账户 live 明文凭据到 Shift 并吊销新账户凭据；`kill_clear` 吊销老/新账户凭据；`click_logout` 替入凭据后自动点击官方退出登录；`off` 保留上游原版。

## 证据

- 合并冲突 4 处全部人工解决（认证文件测试、投影聚合 clippy 写法、架构文档豁免表、切换弹窗上游恢复按钮与本地前置关进程共存）。
- 门禁：7 个 `check-*.mjs`、`rustfmt`、`tsc`、ESLint（9 条既有 warn = 棘轮上限）、`cargo check -p wb-shift-core --tests`、38 项 core 定向单测、85 项前端定向单测全通过。
