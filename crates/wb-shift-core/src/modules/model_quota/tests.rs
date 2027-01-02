use super::*;
use std::io::{Read, Write};
use std::net::TcpListener;

fn fake_account(token: &str) -> Value {
    json!({
        "id": "acc-1",
        "variant": "cn",
        "uid": "uid-test",
        "access_token": token,
    })
}

/// 一次性本地 HTTP 桩：收一条请求，回指定状态与响应体；把请求原文回传给测试断言。
fn spawn_stub(
    status: &'static str,
    body: &'static str,
) -> (
    String,
    std::sync::mpsc::Receiver<String>,
    std::thread::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind stub");
    let addr = listener.local_addr().expect("addr");
    let (tx, rx) = std::sync::mpsc::channel();
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        let mut content_len = 0usize;
        loop {
            let n = stream.read(&mut tmp).unwrap_or(0);
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
            if content_len == 0 {
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&buf[..pos]).to_lowercase();
                    for line in head.lines() {
                        if let Some(v) = line.strip_prefix("content-length:") {
                            content_len = v.trim().parse().unwrap_or(0);
                        }
                    }
                    if buf.len() >= pos + 4 + content_len {
                        break;
                    }
                }
            } else if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                if buf.len() >= pos + 4 + content_len {
                    break;
                }
            }
            if buf.len() > 1_000_000 {
                break;
            }
        }
        let _ = tx.send(String::from_utf8_lossy(&buf).to_string());
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.flush();
    });
    (format!("http://{addr}"), rx, handle)
}

#[test]
fn normalize_entry_maps_percent_status_and_seconds_reset() {
    let normal = normalize_entry(&json!({
        "model": "deepseek-v4.1-flash", "status": "normal", "percent": 70, "reset_at": 1798819322
    }))
    .expect("normal");
    assert_eq!(normal["remainingPercent"], 30);
    assert_eq!(normal["resetAt"], 1_798_819_322_000_i64);
    assert_eq!(normal["limited"], false);

    let exhausted = normalize_entry(&json!({
        "model": "glm-5.3-flash", "status": "pending_auth", "percent": 100, "reset_at": 1798821786
    }))
    .expect("exhausted");
    assert_eq!(exhausted["remainingPercent"], 0);
    assert_eq!(exhausted["limited"], true);

    let full = normalize_entry(&json!({
        "model": "hy4.1-flash", "status": "normal", "percent": 100, "reset_at": 0
    }))
    .expect("full");
    assert_eq!(
        full["limited"], true,
        "剩余 0%（normal 但用满 100%）才算用完"
    );
    assert!(full["resetAt"].is_null(), "reset_at=0 表示没有窗口");

    // 只按剩余 0% 判定：normal 且 0% 已用 → 剩余 100%、不算用完。
    let unused = normalize_entry(&json!({
        "model": "hy4.1-flash", "status": "normal", "percent": 0, "reset_at": 0
    }))
    .expect("unused");
    assert_eq!(unused["remainingPercent"], 100);
    assert_eq!(unused["limited"], false);
    // 非 normal 状态（exhausted / pending_auth / authorized）统一折算为剩余 0%，才算用完。
    let exhausted = normalize_entry(&json!({
        "model": "m", "status": "exhausted", "percent": 50, "reset_at": 0
    }))
    .expect("exhausted");
    assert_eq!(exhausted["remainingPercent"], 0);
    assert_eq!(exhausted["limited"], true);

    // 未知状态归一为 normal；非数字/缺失字段回退默认值；缺 model 丢弃。
    let unknown = normalize_entry(&json!({"model": "m", "status": "weird"})).expect("unknown");
    assert_eq!(unknown["status"], "normal");
    assert!(normalize_entry(&json!({"status": "normal"})).is_none());
}

#[test]
fn parse_progress_response_reports_errors() {
    let ok = parse_progress_response(
        r#"{"code":0,"data":{"models":[{"model":"hy4.1-flash","percent":0,"reset_at":0,"status":"normal"}]}}"#,
    )
    .expect("ok");
    assert_eq!(ok.len(), 1);
    assert!(
        parse_progress_response(r#"{"code":400,"msg":"models must have 1-20 items"}"#)
            .expect_err("错误码")
            .contains("code=400")
    );
    assert!(parse_progress_response("not json").is_err());
    assert!(parse_progress_response(r#"{"code":0,"data":{}}"#).is_err());
}

#[test]
fn extract_free_ids_reads_model_rate_limit_cap_lines() {
    let cfg = json!({
        "productFeaturesConfig": {
            "ModelRateLimitCap": {
                "lines": [
                    {"freeId": "hy4.1-flash", "paidId": "hy4.1-flash-paid"},
                    {"freeId": "hy4.1-flash", "paidId": "dup"},
                    {"freeId": "  ", "paidId": "blank"},
                    {"paidId": "no-free"}
                ]
            }
        }
    });
    assert_eq!(extract_free_ids(&cfg), vec!["hy4.1-flash".to_string()]);
    assert!(extract_free_ids(&json!({})).is_empty());
}

#[tokio::test]
async fn fetch_posts_batches_and_parses_official_shape() {
    // 两个模型 → 一个请求；校验请求行/鉴权头/请求体与解析结果。
    let (base, rx, handle) = spawn_stub(
        "200 OK",
        r#"{"code":0,"msg":"OK","data":{"models":[{"model":"deepseek-v4.1-flash","percent":70,"reset_at":1798819322,"status":"normal"},{"model":"glm-5.3-flash","percent":100,"reset_at":1798821786,"status":"pending_auth"}]}}"#,
    );
    let models = vec![
        "deepseek-v4.1-flash".to_string(),
        "glm-5.3-flash".to_string(),
    ];
    let out = fetch_progress_with_models(&fake_account("fake-token"), &base, &models)
        .await
        .expect("fetch ok");
    handle.join().expect("stub join");
    let request = rx.recv().expect("captured request");
    let lower = request.to_lowercase();
    assert!(
        request.starts_with("POST /v2/chat/rate-limit/progress HTTP/1.1"),
        "{request}"
    );
    assert!(
        lower.contains("authorization: bearer fake-token"),
        "必须带 access token 鉴权"
    );
    assert!(lower.contains("x-client-platform: web"));
    assert!(request.contains("\"models\":[\"deepseek-v4.1-flash\",\"glm-5.3-flash\"]"));
    assert_eq!(out.len(), 2);
    assert_eq!(out[0]["model"], "deepseek-v4.1-flash");
    assert_eq!(out[0]["remainingPercent"], 30);
    assert_eq!(out[0]["resetAt"], 1_798_819_322_000_i64);
    assert_eq!(out[1]["model"], "glm-5.3-flash");
    assert_eq!(out[1]["limited"], true);
}

#[tokio::test]
async fn fetch_rejects_unauthorized_and_missing_token() {
    let (base, _rx, handle) = spawn_stub("401 Unauthorized", r#"{"code":401}"#);
    let err = fetch_progress_with_models(&fake_account("t"), &base, &["hy4.1-flash".into()])
        .await
        .expect_err("401 必须报错");
    handle.join().expect("stub join");
    assert!(err.contains("401"), "{err}");
    assert!(err.contains("访问令牌不可用"), "{err}");

    let err = fetch_progress_with_models(&fake_account("  "), &base, &["hy4.1-flash".into()])
        .await
        .expect_err("空令牌必须报错");
    assert!(err.contains("access token"), "{err}");
    // 空模型列表：不发请求直接返回空。
    assert!(fetch_progress_with_models(&fake_account("t"), &base, &[])
        .await
        .expect("empty")
        .is_empty());
}

#[tokio::test]
async fn fetch_chunks_more_than_twenty_models() {
    // 25 个模型 → 两批（20 + 5），每批一个请求；桩按顺序回两条。
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    let handle = std::thread::spawn(move || {
        let mut bodies = Vec::new();
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            let mut content_len = 0usize;
            loop {
                let n = stream.read(&mut tmp).unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
                if content_len == 0 {
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..pos]).to_lowercase();
                        for line in head.lines() {
                            if let Some(v) = line.strip_prefix("content-length:") {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                        if buf.len() >= pos + 4 + content_len {
                            break;
                        }
                    }
                } else if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    if buf.len() >= pos + 4 + content_len {
                        break;
                    }
                }
            }
            let text = String::from_utf8_lossy(&buf).to_string();
            if let Some(pos) = text.find("\r\n\r\n") {
                bodies.push(text[pos + 4..].to_string());
            }
            let body = r#"{"code":0,"data":{"models":[{"model":"m","percent":0,"reset_at":0,"status":"normal"}]}}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
        bodies
    });
    let models: Vec<String> = (0..25).map(|i| format!("model-{i:02}")).collect();
    let _ = fetch_progress_with_models(&fake_account("t"), &format!("http://{addr}"), &models)
        .await
        .expect("fetch");
    let bodies = handle.join().expect("join");
    assert_eq!(bodies.len(), 2);
    let first: Value = serde_json::from_str(&bodies[0]).expect("json");
    let second: Value = serde_json::from_str(&bodies[1]).expect("json");
    assert_eq!(first["models"].as_array().map(Vec::len), Some(20));
    assert_eq!(second["models"].as_array().map(Vec::len), Some(5));
}

#[test]
fn candidate_models_merge_cache_first_then_static_and_dedupe() {
    let models = merge_candidates(vec!["cached-model".into(), "hy4.1-flash".into()]);
    assert_eq!(models[0], "cached-model", "缓存模型优先");
    assert!(
        models.iter().any(|m| m == "deepseek-v4.1-flash"),
        "内置回退保留"
    );
    let unique: BTreeSet<_> = models.iter().collect();
    assert_eq!(unique.len(), models.len(), "去重");
    // 上限 40（两批），不会无限膨胀
    let many: Vec<String> = (0..100).map(|i| format!("m{i}")).collect();
    assert_eq!(merge_candidates(many).len(), BATCH_SIZE * 2);
}
