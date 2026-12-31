# v0.10.19 发布说明

## 核心：合入上游 `magicapple123/workbuddy-shift` 最新源码（8 个提交，基线 `dbd7a28` → `35e2725`），完整保留本地定制

- 上游新增：VS Code 插件登录页准备入口 `prepare_vscode_ext_login`（#168）；插件 5.x 会话库复制（#173）与关联增量同步（#174）；插件 5.x 会话库写入门禁按目标 DB 归属判定（#175，阶段④）。
- 上游 `fix(oauth): 扫码轮询单飞`（#176）已被作者本人 revert（`35e2725`），净效果为零。
- 本地定制全部保留：四档退出重登下拉框（`reclaim_clear` / `kill_clear` / `click_logout` / `off`）、切换前置关进程、默认勾选全部未同步会话、账号卡片「已被客户端占用」只读态、本地定制高亮与黑块修复、自有更新源与签名、上游同步 workflow、CI 门禁登记。

## 新增：磁盘真实写入抑制（本地性能优化）

- `atomic_write`（131 个调用方的单点入口）在内容与目标文件逐字节一致时跳过真实写入：不再产生 tmp 文件、rename 与 mtime 更新。覆盖设置页配置回写、启动时 exe/app 缓存回写、会话分组缓存、签到/旅行/自动化配置等重复保存场景，减少 SSD 写放大。
- 事件日志（错误日志 / 凭据事件 / 刷新审计 / 操作日志）每行带时间戳，不落入跳过分支，环形重写口径不变；账号库新鲜度校验按内容判定，字节级等价。

## 冲突解决与门禁

- 合并冲突 1 处：`docs/ARCHITECTURE.md` 豁免表行数口径，按合并后实测更新（`lib.rs` 562→563、`client-switch-account-dialog.tsx` 522→528、`switch-account-dialog.tsx` 672 不变）。
- 本地门禁 7 项全过（structure / command-routes / api-contract / rust-locks / companion-contract / rt-gate / versions）；`cargo check -p wb-shift-core --tests`、前端 `tsc` 通过。
- 定向单测：auth_file 36、session_groups 186、switch::tests 11、credential_owner 33、store 新增 2 项全通过。
