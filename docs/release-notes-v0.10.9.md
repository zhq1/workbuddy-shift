<!-- card:begin -->
**0.10.9**：本地定制新增两项设置——「切换产品时不启动客户端」（默认开）与「切换产品时退出对应客户端账户」（默认关，开启后切换前让官方客户端退出当前登录账户并作废旧登录态，切回须重新登录）。
<!-- card:end -->

# WorkBuddy Shift 0.10.9

发布日期：2026-12-23

本版为本地定制版，基于上游 `magicapple123/workbuddy-shift` 0.10.8，新增两项切换产品时的客户端行为开关。

## 一、切换产品时不启动客户端（默认开启）

设置 → 客户端启动 → 「切换产品时不启动客户端」。开启后切换账户仅写入目标账户凭据，不自动拉起官方客户端；关闭则恢复上游行为（关闭 → 写凭据 → 启动）。

## 二、切换产品时退出对应客户端账户（默认关闭）

设置 → 客户端启动 → 「切换产品时退出对应客户端账户」。开启后切换账户前先写官方 `.logged-out` 退出标记并作废旧账户登录态快照，再交割新账户凭据；切回旧账户须重新 OAuth 登录。关闭则保留旧行为（切走留快照、切回免重登）。

仅作用于主 WorkBuddy 客户端切换；IDE / VS Code / JetBrains / CLI 使用各自凭据注入机制，不受此开关影响。

## 三、工程变更

- 新增上游自动同步工作流（每日检测 `upstream/main`，冲突建 Issue，不覆盖现有 Release）。
- 修复格式门禁差异并补齐配置与退出标记单测。

## 出处与许可

本项目为 `workbuddy-switch`（MIT, Copyright (c) 2026 wb-switch）与 `magicapple123/workbuddy-shift`（MIT）的二次开发衍生版本，非原创。上游出处：https://github.com/changexbc/workbuddy-switch 、https://github.com/magicapple123/workbuddy-shift 。完整许可与署名见随附 LICENSE / NOTICE。
