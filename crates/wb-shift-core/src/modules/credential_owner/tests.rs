//! credential_owner 单测：闸门矩阵 / inflight marker / 迁移语义 / 事件证据。

use super::gate::{check_rt_request_readonly, gate_rt_request};
use super::store;
use super::*;
use crate::modules::config::{store_dir, HOME_ENV_VAR};
use crate::modules::refresh_audit::RefreshTrigger;
use serde_json::{json, Value};

struct Sandbox {
    root: std::path::PathBuf,
    previous: Option<std::ffi::OsString>,
}

impl Sandbox {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "wb-shift-credential-owner-{}-{name}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&root).expect("创建沙箱目录");
        let previous = std::env::var_os(HOME_ENV_VAR);
        std::env::set_var(HOME_ENV_VAR, &root);
        Self { root, previous }
    }

    fn store(&self) -> std::path::PathBuf {
        crate::modules::config::store_dir()
    }

    fn account(&self, account: &Value) {
        crate::modules::account::save_accounts(std::slice::from_ref(account)).expect("写账号库");
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        match &self.previous {
            Some(value) => std::env::set_var(HOME_ENV_VAR, value),
            None => std::env::remove_var(HOME_ENV_VAR),
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

async fn lock_env() -> tokio::sync::MutexGuard<'static, ()> {
    crate::modules::TEST_ENV_LOCK.lock().await
}

fn shift_account(id: &str, rt: &str) -> Value {
    json!({
        "id": id,
        "uid": format!("uid-{id}"),
        "variant": "cn",
        "access_token": "at-1",
        "refresh_token": rt,
        "expiresAt": 1_700_000_000_000i64,
    })
}

fn seed(account: &Value, owner: OwnerState, generation: u64, fingerprint: &str) {
    let identity = store::account_key(account).expect("账号键");
    store::update_owner_file(|accounts| {
        accounts.insert(
            identity,
            OwnerRecord {
                owner,
                generation,
                fingerprint: fingerprint.to_string(),
                updated_at: 1,
                updated_by: "test".to_string(),
                reason: "test".to_string(),
                rt_jti_prefix: String::new(),
            },
        );
    })
    .expect("写 owner 文件");
}

fn fingerprint(account: &Value) -> String {
    store::fingerprint_of(account)
}

fn gate(account: &Value, trigger: RefreshTrigger) -> RtGateDecision {
    gate_rt_request(account, trigger, None)
}

/// readonly：所有 trigger 都 Block(ReadOnlyDevice)，且事件里 allowed 行数 = 0。
#[tokio::test]
async fn readonly_blocks_every_trigger_with_zero_allowed_events() {
    let _env = lock_env().await;
    let sandbox = Sandbox::new("readonly");
    let account = shift_account("acc-readonly", "rt-readonly");
    sandbox.account(&account);
    seed(&account, OwnerState::Shift, 3, &fingerprint(&account));
    store::write_renewal_role(RenewalRole::ReadOnly).expect("写角色");
    for trigger in [
        RefreshTrigger::Keepalive,
        RefreshTrigger::Manual,
        RefreshTrigger::Verify,
        RefreshTrigger::Travel,
        RefreshTrigger::Credits,
        RefreshTrigger::Checkin,
        RefreshTrigger::Rotate,
    ] {
        assert_eq!(
            gate(&account, trigger),
            RtGateDecision::Block(RtBlock::ReadOnlyDevice),
            "readonly 必须阻断 {trigger:?}"
        );
    }
    let events = read_gate_events(&sandbox);
    assert!(!events.is_empty(), "每个入口都要有事件证据");
    assert!(
        events
            .iter()
            .all(|event| event["decision"] == json!("blocked")),
        "readonly 端不允许出现 allowed 行：{events:?}"
    );
    assert!(events
        .iter()
        .all(|event| event["role"] == json!("readonly")));
}

/// owner 文件缺失 = 迁移期：全部 unknown、0 RT。
#[tokio::test]
async fn missing_owner_file_blocks_as_migration() {
    let _env = lock_env().await;
    let sandbox = Sandbox::new("migration");
    let account = shift_account("acc-migrate", "rt-migrate");
    sandbox.account(&account);
    assert_eq!(
        gate(&account, RefreshTrigger::Keepalive),
        RtGateDecision::Block(RtBlock::MigrationRequired)
    );
    assert!(super::renewal_ownership_snapshot()["accounts"][0]["allowed"] == json!(false));
}

/// owner 各状态矩阵：unknown / official_client / handoff_pending / response_unknown / revoked。
#[tokio::test]
async fn owner_state_matrix_blocks() {
    let _env = lock_env().await;
    let sandbox = Sandbox::new("states");
    let cases = [
        (OwnerState::Unknown, RtBlock::OwnerUnknown),
        (OwnerState::OfficialClient, RtBlock::OfficialClientOwned),
        (OwnerState::HandoffPending, RtBlock::HandoffPending),
        (OwnerState::ResponseUnknown, RtBlock::ResponseUnknown),
        (OwnerState::Revoked, RtBlock::Revoked),
    ];
    for (index, (owner, expected)) in cases.into_iter().enumerate() {
        let account = shift_account(&format!("acc-state-{index}"), "rt-state");
        sandbox.account(&account);
        seed(&account, owner, 2, &fingerprint(&account));
        assert_eq!(
            gate(&account, RefreshTrigger::Manual),
            RtGateDecision::Block(expected),
            "owner={owner:?} 必须被阻断（Manual 也一样）"
        );
    }
}

/// shift + 指纹不一致 => GenerationMismatch；一致 => Allow(当前代次)。
#[tokio::test]
async fn shift_fingerprint_gate_and_allow_generation() {
    let _env = lock_env().await;
    let sandbox = Sandbox::new("fingerprint");
    let account = shift_account("acc-fp", "rt-current");
    sandbox.account(&account);
    seed(&account, OwnerState::Shift, 7, "0000000000000000");
    assert_eq!(
        gate(&account, RefreshTrigger::Credits),
        RtGateDecision::Block(RtBlock::GenerationMismatch)
    );
    seed(&account, OwnerState::Shift, 7, &fingerprint(&account));
    assert_eq!(
        gate(&account, RefreshTrigger::Credits),
        RtGateDecision::Allow { generation: 7 }
    );
}

/// 自己刚写的 inflight marker 必须被忽略（否则锁内复判永远 response_unknown）。
#[tokio::test]
async fn own_inflight_marker_is_ignored_but_fresh_other_marker_blocks_in_progress() {
    let _env = lock_env().await;
    let sandbox = Sandbox::new("inflight");
    let account = shift_account("acc-inflight", "rt-inflight");
    sandbox.account(&account);
    seed(&account, OwnerState::Shift, 1, &fingerprint(&account));
    let attempt_id =
        begin_inflight_attempt(&account, RefreshTrigger::Keepalive, 1).expect("写 marker");
    assert_eq!(
        gate(&account, RefreshTrigger::Keepalive),
        RtGateDecision::Block(RtBlock::RequestInProgress),
        "另一个刷新正在进行时阻断"
    );
    assert_eq!(
        gate_rt_request(&account, RefreshTrigger::Keepalive, Some(&attempt_id)),
        RtGateDecision::Allow { generation: 1 },
        "必须忽略自己的 attempt"
    );
    assert_eq!(
        check_rt_request_readonly(&account, Some(&attempt_id)),
        RtGateDecision::Allow { generation: 1 }
    );
    // 若把自己 attemptId 当成别人的（模拟串号）也必须 fail closed。
    assert_eq!(
        check_rt_request_readonly(&account, None),
        RtGateDecision::Block(RtBlock::RequestInProgress)
    );
    finish_inflight_attempt(&account, &attempt_id);
    assert_eq!(
        gate(&account, RefreshTrigger::Keepalive),
        RtGateDecision::Allow { generation: 1 },
        "正常收尾后 marker 必须清掉"
    );
}

/// 过期残留 marker（>5 分钟）且盘上凭据没前进 => response_unknown 并持久化。
#[tokio::test]
async fn stale_inflight_marker_blocks_response_unknown() {
    let _env = lock_env().await;
    let sandbox = Sandbox::new("stale");
    let account = shift_account("acc-stale", "rt-stale");
    sandbox.account(&account);
    seed(&account, OwnerState::Shift, 4, &fingerprint(&account));
    let _attempt = begin_inflight_attempt(&account, RefreshTrigger::Travel, 4).expect("写 marker");
    // 模拟一次进程重启后的内存态（pending 凭据/时间源清空，磁盘文件保留）。
    crate::modules::refresh::reset_process_state_for_test();
    // 把 marker 的 startedAt 拨老（直接改文件内容）。
    let path = store::marker_path_at(&store_dir(), "acc-stale");
    let text = std::fs::read_to_string(&path).expect("读 marker");
    let mut marker: Value = serde_json::from_str(&text).expect("解析");
    marker["startedAt"] = json!(1_600_000_000_000i64);
    std::fs::write(&path, marker.to_string()).expect("写回旧 marker");
    assert_eq!(
        gate(&account, RefreshTrigger::Travel),
        RtGateDecision::Block(RtBlock::ResponseUnknown)
    );
}

/// 刷新成功落盘后 owner 代次 +1、fingerprint=新 RT；revoked 粘性只有 OAuth 清除。
#[tokio::test]
async fn commit_advances_generation_and_revoked_is_sticky_until_oauth() {
    let _env = lock_env().await;
    let sandbox = Sandbox::new("commit");
    let mut account = shift_account("acc-commit", "rt-old");
    sandbox.account(&account);
    seed(&account, OwnerState::Shift, 1, &fingerprint(&account));
    account["refresh_token"] = json!("rt-new");
    account["access_token"] = json!("at-new");
    let generation = commit_refresh_success(&account, 1).expect("提交成功");
    assert_eq!(generation, 2);
    assert_eq!(
        gate(&account, RefreshTrigger::Keepalive),
        RtGateDecision::Allow { generation: 2 }
    );
    record_refresh_revoked(&account).expect("记吊销");
    assert_eq!(
        gate(&account, RefreshTrigger::Manual),
        RtGateDecision::Block(RtBlock::Revoked)
    );
    // 续期成功与导入都不得把 revoked 洗白。
    assert_eq!(commit_refresh_success(&account, 2).expect("不崩"), 2);
    note_import(&account);
    note_switch_outcome(&account, None, false).expect("不崩");
    assert_eq!(
        gate(&account, RefreshTrigger::Manual),
        RtGateDecision::Block(RtBlock::Revoked)
    );
    // OAuth 重登是唯一清除路径。
    account["refresh_token"] = json!("rt-oauth");
    note_oauth_relogin(&account).expect("OAuth 写回");
    assert_eq!(
        gate(&account, RefreshTrigger::Manual),
        RtGateDecision::Allow { generation: 1 }
    );
}

/// 导入 => unknown/gen 0（revoked 保持）；官方 live 导入 => official_client。
#[tokio::test]
async fn import_states() {
    let _env = lock_env().await;
    let sandbox = Sandbox::new("import");
    let account = shift_account("acc-import", "rt-import");
    sandbox.account(&account);
    seed(&account, OwnerState::Shift, 5, &fingerprint(&account));
    note_import(&account);
    assert_eq!(
        gate(&account, RefreshTrigger::Keepalive),
        RtGateDecision::Block(RtBlock::OwnerUnknown)
    );
    note_import_local(&account).expect("官方 live 导入");
    assert_eq!(
        gate(&account, RefreshTrigger::Keepalive),
        RtGateDecision::Block(RtBlock::OfficialClientOwned)
    );
}

/// 闸门事件固定 8 字段且不含 token / uid / 邮箱 / 路径。
#[tokio::test]
async fn gate_events_have_fixed_redacted_fields() {
    let _env = lock_env().await;
    let sandbox = Sandbox::new("events");
    let account = shift_account("acc-event", "rt-event");
    sandbox.account(&account);
    seed(&account, OwnerState::Shift, 1, &fingerprint(&account));
    let _ = gate(&account, RefreshTrigger::Keepalive);
    let events = read_gate_events(&sandbox);
    let event = events.last().expect("至少一条事件");
    let object = event.as_object().expect("对象");
    assert_eq!(object.len(), 8, "固定 8 字段：{event}");
    assert_eq!(event["decision"], json!("allowed"));
    assert_eq!(event["trigger"], json!("keepalive"));
    assert_eq!(event["account"], json!(1));
    for forbidden in ["uid", "email", "token", "path", "refreshToken"] {
        assert!(event.get(forbidden).is_none(), "{event}");
    }
}

/// 切号前置：shift 也要求指纹一致；official_client 只在“目标是当前 live 账号”时放行。
#[tokio::test]
async fn switch_precondition_requires_shift_fingerprint_and_live_noop() {
    let _env = lock_env().await;
    let sandbox = Sandbox::new("switch-precondition");
    let account = shift_account("acc-switch-pre", "rt-1");
    sandbox.account(&account);
    seed(&account, OwnerState::Shift, 1, &fingerprint(&account));

    assert!(
        switch_precondition(&account, false).is_ok(),
        "shift + 指纹一致应允许切号"
    );
    let mut tampered = account.clone();
    tampered["refresh_token"] = json!("rt-other");
    assert!(
        switch_precondition(&tampered, false).is_err(),
        "账号库被改成另一代（GenerationMismatch）时不得写进客户端"
    );

    seed(
        &account,
        OwnerState::OfficialClient,
        1,
        &fingerprint(&account),
    );
    assert!(
        switch_precondition(&account, false).is_err(),
        "official_client 非空操作切换必须拒绝（旧 RT 可能已被客户端轮换）"
    );
    assert!(
        switch_precondition(&account, true).is_ok(),
        "目标就是当前 live 账号时是空操作，允许"
    );

    let revoked = shift_account("acc-switch-revoked", "rt-r");
    sandbox.account(&revoked);
    seed(&revoked, OwnerState::Revoked, 1, &fingerprint(&revoked));
    assert!(
        switch_precondition(&revoked, true).is_err(),
        "revoked 粘性：即使空操作也不得洗白"
    );
}

/// snapshot 覆盖账号库全部账号（owner 表缺失的也出现为 unknown/allowed=false）。
#[tokio::test]
async fn ownership_snapshot_covers_all_accounts() {
    let _env = lock_env().await;
    let _sandbox = Sandbox::new("snapshot");
    let first = shift_account("acc-snap-1", "rt-1");
    let second = shift_account("acc-snap-2", "rt-2");
    crate::modules::account::save_accounts(&[first.clone(), second.clone()]).expect("写账号库");
    seed(&first, OwnerState::Shift, 1, &fingerprint(&first));
    let snapshot = renewal_ownership_snapshot();
    let entries = snapshot["accounts"].as_array().expect("数组");
    assert_eq!(entries.len(), 2);
    let unknown = entries
        .iter()
        .find(|entry| entry["accountId"] == json!("acc-snap-2"))
        .expect("第二个账号");
    assert_eq!(unknown["owner"], json!("unknown"));
    assert_eq!(unknown["allowed"], json!(false));
    assert!(unknown.get("uid").is_none(), "快照不得含 uid");
}

/// save_renewal_role 只接受白名单键 role。
#[tokio::test]
async fn save_role_rejects_invalid_values() {
    let _env = lock_env().await;
    let _sandbox = Sandbox::new("role");
    assert!(save_renewal_role(&json!({"role": "primary"})).is_ok());
    assert_eq!(load_renewal_role_with_defaults()["role"], json!("primary"));
    let error = save_renewal_role(&json!({"role": "owner"})).expect_err("非法角色");
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
}

fn read_gate_events(sandbox: &Sandbox) -> Vec<Value> {
    let path = sandbox.store().join(REFRESH_GATE_EVENTS_FILE_NAME);
    match std::fs::read_to_string(&path) {
        Ok(text) => text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| serde_json::from_str(line).expect("解析事件行"))
            .collect(),
        Err(_) => Vec::new(),
    }
}

/// 切号把 live 交给 target 时，**被切走的**那条记录必须用自己的账号当种子。
///
/// 旧实现在 `or_insert_with` 里统一用 target 算指纹与 jti，于是 previous 的新记录带着
/// target 的 RT 指纹（实测现场：两个不同账号的 fingerprint / rtJtiPrefix 完全相同）。
/// 该账号此后一律判 `generation_mismatch`、永久无法续期，诊断包里的 jti 也指向别人。
#[tokio::test]
async fn switch_outcome_seeds_previous_record_with_its_own_fingerprint() {
    let _env = lock_env().await;
    let _sandbox = Sandbox::new("switch-seed");
    let target = shift_account("acc-target", "rt-target");
    let previous = shift_account("acc-previous", "rt-previous");
    crate::modules::account::save_accounts(&[target.clone(), previous.clone()]).expect("写账号库");

    note_switch_outcome(&target, Some(&previous), false).expect("记录切号结果");

    let store::OwnerFileState::Loaded(owner) = store::read_owner_file() else {
        panic!("owner 文件必须可读");
    };
    let previous_id = store::account_key(&previous).expect("previous 键");
    let target_id = store::account_key(&target).expect("target 键");
    let previous_record = owner.get(&previous_id).expect("previous 必须有记录");
    let target_record = owner.get(&target_id).expect("target 必须有记录");

    assert_eq!(previous_record.owner, OwnerState::HandoffPending);
    assert_eq!(
        previous_record.fingerprint,
        fingerprint(&previous),
        "previous 记录必须带自己的 RT 指纹"
    );
    assert_ne!(
        previous_record.fingerprint,
        fingerprint(&target),
        "previous 记录不得带 target 的指纹（跨账号串号）"
    );
    assert_eq!(
        target_record.fingerprint,
        fingerprint(&target),
        "target 记录带自己的指纹"
    );
}

/// 已验证交接：把 adopt 到的那一代登记为 previous 记录指纹，切回时能收回并放行。
///
/// 这是「切走就切不回」的修复点：旧的 `note_switch_outcome` 对 previous 不更新指纹，
/// 记录里停在 adopt 之前的旧代；切回时 `claim_back_ownership` 永远判不一致，只能 OAuth。
#[tokio::test]
async fn verified_switch_records_handoff_generation_and_allows_switch_back() {
    let _env = lock_env().await;
    let _sandbox = Sandbox::new("switch-back");
    let target = shift_account("acc-back-target", "rt-target");
    let mut previous = shift_account("acc-back-previous", "rt-old");
    crate::modules::account::save_accounts(&[target.clone(), previous.clone()]).expect("写账号库");

    // 交接前 adopt 到了客户端的新一代：账号库换成 rt-adopted，owner 记录还停在旧代。
    let old_fingerprint = fingerprint(&previous);
    previous["refresh_token"] = json!("rt-adopted");
    crate::modules::account::upsert_account(&previous).expect("回填 adopt");
    seed(&previous, OwnerState::Shift, 2, &old_fingerprint);

    note_switch_outcome(&target, Some(&previous), true).expect("记录切号结果");

    let store::OwnerFileState::Loaded(owner) = store::read_owner_file() else {
        panic!("owner 文件必须可读");
    };
    let key = store::account_key(&previous).expect("previous 键");
    let record = owner.get(&key).expect("previous 必须有记录");
    assert_eq!(record.owner, OwnerState::OfficialClient);
    assert_eq!(
        record.fingerprint,
        fingerprint(&previous),
        "必须登记「交接时那一代」，而不是 adopt 之前的旧指纹"
    );

    assert!(claim_back_for_switch(&previous), "指纹一致应收回所有权");
    assert!(
        switch_precondition(&previous, false).is_ok(),
        "收回后必须允许切回"
    );

    // 账号库被换成另一代（比如被别的程序改过）时不得收回。
    let mut tampered = previous.clone();
    tampered["refresh_token"] = json!("rt-other");
    assert!(
        !claim_back_for_switch(&tampered),
        "指纹不一致不得收回（会把未登记的代次写进客户端）"
    );
}

/// 未验证交接（信封 live / 读不出）即使指纹一致，也不在切号前置里收回。
#[tokio::test]
async fn handoff_pending_is_not_claimed_for_switch() {
    let _env = lock_env().await;
    let sandbox = Sandbox::new("handoff-no-claim");
    let account = shift_account("acc-hp", "rt-hp");
    sandbox.account(&account);
    seed(
        &account,
        OwnerState::HandoffPending,
        1,
        &fingerprint(&account),
    );

    assert!(
        !claim_back_for_switch(&account),
        "未验证交接拿不到客户端那一代，不得在切号时收回"
    );
    assert!(
        switch_precondition(&account, false).is_err(),
        "仍未验证交接时必须阻断，走安全交接 / OAuth"
    );
}

/// 有登录态快照时：`handoff_pending` 改判 `official_client`，前置闸放行；`revoked` 不受影响。
#[tokio::test]
async fn handoff_snapshot_allows_switch_back_without_clearing_revoked() {
    let _env = lock_env().await;
    let _sandbox = Sandbox::new("handoff-snapshot");
    let account = shift_account("acc-handoff", "rt-handoff");
    _sandbox.account(&account);
    seed(&account, OwnerState::HandoffPending, 1, "");

    assert!(
        switch_precondition_with_handoff(&account, false, true).is_ok(),
        "已有可用快照时，交接中的账号也允许按快照切回"
    );
    note_handoff_snapshot(&account).expect("记录快照");
    assert_eq!(
        owner_state_lookup(&account),
        OwnerLookup::State(OwnerState::OfficialClient)
    );
    assert!(
        switch_precondition_with_handoff(&account, false, true).is_ok(),
        "有可用快照时必须允许切回（走快照写回，不走 OAuth）"
    );
    assert!(
        switch_precondition_with_handoff(&account, false, false).is_err(),
        "没有快照时仍必须阻断，避免把库里的旧 RT 写回"
    );

    // 吊销粘性：有快照也不能把 revoked 洗成 official_client。
    let revoked = shift_account("acc-revoked", "rt-revoked");
    _sandbox.account(&revoked);
    seed(&revoked, OwnerState::Revoked, 1, "");
    let _ = note_handoff_snapshot(&revoked);
    assert_eq!(
        owner_state_lookup(&revoked),
        OwnerLookup::State(OwnerState::Revoked),
        "revoked 只能由 OAuth 清除"
    );
}

/// issue #113：`handoffClaimable` 与 `adopt_plaintext_live_credentials` 同真假。
///
/// 账号库始终是明文。变的是 live 认证文件：信封 / 同账号明文 / 别人 / 缺失 / 损坏。
/// 只读角色和 revoked 不改这个布尔——它们由 `claim_shift_handoff` 另拒，快照只回答
/// 「live 明文能不能 adopt」。
#[tokio::test]
async fn snapshot_handoff_claimable_matches_plaintext_adopt() {
    let _env = lock_env().await;
    let sandbox = Sandbox::new("handoff-claimable");
    let account = shift_account("acc-claim", "rt-store");
    sandbox.account(&account);
    seed(&account, OwnerState::Unknown, 0, "");

    let check = |live: bool, claimable: bool| {
        let snapshot = renewal_ownership_snapshot();
        let entry = snapshot["accounts"]
            .as_array()
            .expect("accounts")
            .iter()
            .find(|item| item["accountId"] == json!("acc-claim"))
            .expect("acc-claim");
        assert_eq!(entry["live"], json!(live));
        assert_eq!(entry["handoffClaimable"], json!(claimable));
        assert_eq!(
            crate::modules::refresh::adopt_plaintext_live_credentials(&account).is_some(),
            claimable,
            "快照必须与 adopt_plaintext_live_credentials 同真假"
        );
    };

    check(false, false);

    write_live_auth("not-json");
    check(false, false);

    write_live_auth(&live_auth_body(
        "uid-other",
        json!("at-other"),
        json!("rt-other"),
    ));
    check(false, false);

    write_live_auth(&live_auth_body(
        "uid-acc-claim",
        json!({ "$wbEncrypted": true, "envelope": "AA==" }),
        json!({ "$wbEncrypted": true, "envelope": "BB==" }),
    ));
    check(true, false);

    write_live_auth(&live_auth_body(
        "uid-acc-claim",
        json!("at-live"),
        json!({ "$wbEncrypted": true, "envelope": "rt-envelope" }),
    ));
    check(true, true);

    write_live_auth(&live_auth_body(
        "uid-acc-claim",
        json!("at-live"),
        json!("rt-live"),
    ));
    check(true, true);

    write_live_auth(
        &serde_json::to_string(&json!({
            "account": {"uid": "uid-acc-claim"},
            "auth": {}
        }))
        .expect("序列化缺 token 的 live 文件"),
    );
    check(true, false);

    // 只读角色、revoked 都不改这个布尔：快照只回答「live 明文能不能 adopt」。
    store::write_renewal_role(RenewalRole::ReadOnly).expect("写只读角色");
    write_live_auth(&live_auth_body(
        "uid-acc-claim",
        json!("at-live"),
        json!("rt-live"),
    ));
    {
        let snapshot = renewal_ownership_snapshot();
        let entry = snapshot["accounts"][0].clone();
        assert_eq!(snapshot["role"], json!("readonly"));
        assert_eq!(entry["allowed"], json!(false));
        assert_eq!(entry["handoffClaimable"], json!(true));
        assert!(crate::modules::refresh::adopt_plaintext_live_credentials(&account).is_some());
    }

    store::write_renewal_role(RenewalRole::Primary).expect("写回主机");
    seed(&account, OwnerState::Revoked, 1, "");
    {
        let entry = renewal_ownership_snapshot()["accounts"][0].clone();
        assert_eq!(entry["owner"], json!("revoked"));
        assert_eq!(entry["handoffClaimable"], json!(true));
    }
}

fn live_auth_path() -> std::path::PathBuf {
    crate::modules::variant::WbVariant::Cn.auth_file_path()
}

fn write_live_auth(body: &str) {
    let path = live_auth_path();
    std::fs::create_dir_all(path.parent().expect("认证文件有父目录")).expect("创建认证目录");
    std::fs::write(&path, body).expect("写 live 认证文件");
}

fn live_auth_body(uid: &str, access_token: Value, refresh_token: Value) -> String {
    serde_json::to_string(&json!({
        "account": {"uid": uid},
        "auth": {
            "accessToken": access_token,
            "refreshToken": refresh_token,
        }
    }))
    .expect("序列化 live 认证文件")
}

/// 本地定制：旧账户退出、新账户待客户端登录且凭据只读（零全局 live 文件依赖）。
#[tokio::test]
async fn client_logout_and_login_pending_states_are_readonly() {
    let _env = lock_env().await;
    let sandbox = Sandbox::new("client-login-state");
    let previous = shift_account("acc-old", "rt-old");
    let target = shift_account("acc-new", "rt-new");
    sandbox.account(&target);

    note_client_logout(&previous).expect("记录旧账户退出");
    let old_identity = store::account_key(&previous).expect("旧账号键");
    match store::read_owner_file() {
        store::OwnerFileState::Loaded(accounts) => {
            let record = accounts.get(&old_identity).expect("旧账户记录");
            assert_eq!(record.owner, OwnerState::Revoked);
            assert_eq!(record.reason, "local-logged-out");
        }
        other => panic!("owner 文件不可读：{other:?}"),
    }

    note_client_login_pending(&target).expect("记录待客户端登录");
    assert!(client_login_pending(&target));
    assert!(switch_precondition(&target, false).is_ok());
    assert!(
        matches!(
            gate(&target, RefreshTrigger::Keepalive),
            RtGateDecision::Block(_)
        ),
        "待登录态不得放行 RT"
    );
    assert!(
        matches!(
            gate(&previous, RefreshTrigger::Keepalive),
            RtGateDecision::Block(_)
        ),
        "已退出旧账户不得放行 RT"
    );
}

/// 纯函数判定矩阵：身份匹配 + 刷新时刻严格前进才迁移为「正在使用客户端（只读）」。
#[test]
fn client_login_confirmation_requires_matching_identity_and_newer_refresh() {
    use std::collections::BTreeMap;
    let target = shift_account("acc-new", "rt-new");
    let identity = store::account_key(&target).expect("目标账号键");
    let mut accounts = BTreeMap::new();
    accounts.insert(
        identity.clone(),
        OwnerRecord {
            owner: OwnerState::OfficialClient,
            generation: 1,
            fingerprint: fingerprint(&target),
            updated_at: 1_000,
            updated_by: "switch".to_string(),
            reason: "needs_client_login".to_string(),
            rt_jti_prefix: String::new(),
        },
    );

    assert_eq!(
        super::gate::apply_client_login_confirmation(&mut accounts, None, Some(2_000)),
        None
    );
    assert_eq!(
        super::gate::apply_client_login_confirmation(&mut accounts, Some("acc-other"), Some(2_000)),
        None
    );
    assert_eq!(
        super::gate::apply_client_login_confirmation(&mut accounts, Some(&identity), Some(1_000)),
        None,
        "刷新时刻未前进不得确认登录"
    );
    assert_eq!(
        super::gate::apply_client_login_confirmation(&mut accounts, Some(&identity), Some(2_000)),
        Some(identity.clone())
    );
    let record = accounts.get(&identity).expect("目标账户记录");
    assert_eq!(record.owner, OwnerState::OfficialClient);
    assert_eq!(record.reason, "active_client");
    assert_eq!(
        super::gate::apply_client_login_confirmation(&mut accounts, Some(&identity), Some(3_000)),
        None,
        "已确认态不得重复迁移"
    );
}

/// 非待登录态（shift / revoked / handoff_pending）不得被确认路径改写。
#[test]
fn client_login_confirmation_ignores_other_owner_states() {
    use std::collections::BTreeMap;
    let target = shift_account("acc-other", "rt-other");
    let identity = store::account_key(&target).expect("账号键");
    for owner in [
        OwnerState::Shift,
        OwnerState::Revoked,
        OwnerState::HandoffPending,
        OwnerState::Unknown,
    ] {
        let mut accounts = BTreeMap::new();
        accounts.insert(
            identity.clone(),
            OwnerRecord {
                owner,
                generation: 1,
                fingerprint: fingerprint(&target),
                updated_at: 1_000,
                updated_by: "test".to_string(),
                reason: "needs_client_login".to_string(),
                rt_jti_prefix: String::new(),
            },
        );
        assert_eq!(
            super::gate::apply_client_login_confirmation(
                &mut accounts,
                Some(&identity),
                Some(2_000)
            ),
            None
        );
        assert_eq!(accounts.get(&identity).expect("记录").owner, owner);
    }
}

/// 本地定制默认档 `reclaim_clear`：老账户 live 明文取回后交回 Shift，
/// 即使此前是 Revoked 也凭「明文 live 验证通过」恢复，且指纹对齐当前代。
#[tokio::test]
async fn client_reclaimed_returns_ownership_to_shift() {
    let _env = lock_env().await;
    let sandbox = Sandbox::new("client-reclaimed");
    let previous = shift_account("acc-old", "rt-old");
    let mut adopted = previous.clone();
    adopted["refresh_token"] = json!("rt-live-reclaimed");
    sandbox.account(&adopted);

    note_client_logout(&previous).expect("先按已退出记吊销");
    let identity = store::account_key(&previous).expect("旧账号键");
    note_client_reclaimed(&previous, &adopted).expect("记录取回老账户凭据");

    match store::read_owner_file() {
        store::OwnerFileState::Loaded(accounts) => {
            let record = accounts.get(&identity).expect("旧账户记录");
            assert_eq!(record.owner, OwnerState::Shift);
            assert_eq!(record.fingerprint, fingerprint(&adopted));
            assert_eq!(record.reason, "");
            assert!(record.generation >= 1);
        }
        other => panic!("owner 文件不可读：{other:?}"),
    }
    assert!(
        matches!(
            check_rt_request_readonly(&adopted, None),
            RtGateDecision::Allow { .. }
        ),
        "取回后的老账户应可由 Shift 正常续期"
    );
}

/// 本地定制「凭据被吊销也能切换账户并同步数据」：前置闸只放行 revoked 一条；
/// 其余阻断不变；刷新闸门保持阻断；吊销粘性不被 needs_client_login 洗掉。
#[tokio::test]
async fn allow_revoked_switch_opens_only_revoked_and_keeps_gate_and_stickiness() {
    let _env = lock_env().await;
    let sandbox = Sandbox::new("allow-revoked");
    let revoked = shift_account("acc-allow-revoked", "rt-r");
    sandbox.account(&revoked);
    seed(&revoked, OwnerState::Revoked, 1, &fingerprint(&revoked));

    // 开关开：revoked 目标放行（即使不是当前 live、没有快照）。
    assert!(
        switch_precondition_allowing_revoked(&revoked, false, false, true).is_ok(),
        "开关开时 revoked 目标应放行"
    );
    // 开关关：恢复原行为，阻断。
    assert!(
        switch_precondition_allowing_revoked(&revoked, false, false, false).is_err(),
        "开关关时 revoked 目标仍应阻断"
    );
    // 既有入口（allow=false）行为不变。
    assert!(switch_precondition_with_handoff(&revoked, false, false).is_err());
    // is_revoked 判定正确。
    assert!(is_revoked(&revoked));

    // 放行切号不解除刷新闸门：revoked 仍 Block。
    assert_eq!(
        gate(&revoked, RefreshTrigger::Keepalive),
        RtGateDecision::Block(RtBlock::Revoked),
        "开关不得放行被吊销凭据的续期"
    );
    // 吊销粘性：note_client_login_pending 不得把 revoked 洗成 official_client。
    note_client_login_pending(&revoked).expect("调用不崩");
    let accounts = match store::read_owner_file() {
        store::OwnerFileState::Loaded(accounts) => accounts,
        other => panic!("owner 文件应可读：{other:?}"),
    };
    let record = accounts
        .get(&store::account_key(&revoked).expect("账号键"))
        .expect("记录存在");
    assert_eq!(record.owner, OwnerState::Revoked, "吊销状态必须保持粘性");
    assert_ne!(record.reason, "needs_client_login");

    // 其余阻断不受开关影响：response_unknown 即使 allow=true 仍阻断。
    let unknown = shift_account("acc-allow-unknown", "rt-u");
    sandbox.account(&unknown);
    seed(&unknown, OwnerState::ResponseUnknown, 1, "");
    assert!(
        switch_precondition_allowing_revoked(&unknown, false, false, true).is_err(),
        "response_unknown 不在放行范围内"
    );
    // official_client 非 live 且无快照：即使 allow=true 仍阻断。
    let official = shift_account("acc-allow-official", "rt-o");
    sandbox.account(&official);
    seed(
        &official,
        OwnerState::OfficialClient,
        1,
        &fingerprint(&official),
    );
    assert!(
        switch_precondition_allowing_revoked(&official, false, false, true).is_err(),
        "official_client 不在放行范围内"
    );
}
