//! WorkBuddy/CLI 日志行解析：传输行、归因、时间戳、重置时刻与请求身份。

use super::*;

/// 回显行：WorkBuddy 会把工具输出 / 命令回显整段塞进 `[SandboxShell] ProcessOutput …
/// | content=…`（及 Sandbox 系列的 stdout/stderr 摘要），其中可能带着**别处日志的原文**
/// ——包括 429 行与其 requestId。按原样解析会把回显当成真事件（截断行还会错落归因到回显
/// 会话的模型上，2026-09-18 实证 glm 假 chip、hitCount 虚高）。
///
/// ⚠️ 只认**外层载体**：行首方括号标签段里的 `SandboxShell`，或标签之后正文开头的
/// `ProcessOutput` / `sandbox attempt output`。不按整行判定 —— 真实 429 正文
/// （IDE 的 `Agent execution failed` 带完整请求体）里出现 `stdout(` / `stderr(` /
/// `content=` 是常事，整行匹配会把真事件一起误删（2026-09-20 审查反例）。
pub(crate) fn is_transport_line(line: &str) -> bool {
    let (tags, body) = split_logger_tags(line);
    tags.contains(TRANSPORT_TAG)
        || body.starts_with(TRANSPORT_OUTPUT_MARKER)
        || body.starts_with(SANDBOX_OUTPUT_MARKER)
}

/// 把一行拆成「外层 logger 标签段」与「正文」。
///
/// 标签段 = 行首连续的 `[…]`（业务日志的 `[时间] [级别] [pid=…] [Tag]`）；正文可能原样
/// 引用别的日志行，两者必须分开看，否则正文里的载体字样会被误判成传输行。
pub(crate) fn split_logger_tags(line: &str) -> (&str, &str) {
    let bytes = line.as_bytes();
    let mut cursor = 0;
    loop {
        let mut index = cursor;
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        if bytes.get(index) != Some(&b'[') {
            break;
        }
        let Some(close) = line[index..].find(']') else {
            break;
        };
        cursor = index + close + 1;
    }
    (&line[..cursor], line[cursor..].trim_start())
}

/// WorkBuddy 格式（含 CLI）的事件 id 与模型归因。
///
/// 事件 id 取行尾 `(requestId/sessionId)`，回退行内 `sessionId=`，再回退
/// **紧随其后**（`CLASSIFIER_FALLBACK_MS` 内）的分类器行；模型走
/// `requestId → model`（`[ModelProvider] Sending request`）→ 该会话最近一次
/// `resolved model=` → 未知（不猜）。
///
/// ⚠️ 分类器兜底必须带时间窗：会话日志会把任意文本原样回显进文件（诊断命令、
/// 工具输出），无时间窗时无身份的回显行会错归到「最近一次分类器会话」上
/// （2026-09-18 glm 假 chip 实证）。
pub(crate) fn workbuddy_attribution(
    line: &str,
    request_models: &HashMap<String, String>,
    session_models: &HashMap<String, String>,
    classifier_session: Option<&str>,
) -> (Option<String>, Option<String>) {
    let (request_id, session_id) = match request_pair(line) {
        Some((request, session)) => (Some(request), Some(session)),
        None => (None, None),
    };
    let session_id = session_id
        .or_else(|| field_after(line, "sessionId=").map(str::to_string))
        .or_else(|| classifier_session.map(str::to_string));
    let model = request_id
        .as_deref()
        .and_then(|request| request_models.get(request))
        .or_else(|| {
            session_id
                .as_deref()
                .and_then(|session| session_models.get(session))
        })
        .cloned();
    (session_id, model)
}

/// `logs/<日期>/sdk/conversations/<会话 UUID>.log` 的文件名就是会话 id。
///
/// 路径形态必须匹配（祖父目录 `sdk`、父目录 `conversations`）：业务日志是
/// `<工作区>__<hash>.log`，但别的目录下也可能出现 UUID 文件名 —— 只按文件名认领会把它们
/// 当成会话 id，把模型线索写进错误的会话（2026-09-20 审查：限定 SDK conversations 形态）。
pub(crate) fn session_from_file_name(path: &Path) -> Option<String> {
    let conversations = path.parent()?;
    if conversations.file_name()?.to_str()? != SDK_CONVERSATIONS_DIR {
        return None;
    }
    if conversations.parent()?.file_name()?.to_str()? != SDK_LOG_DIR {
        return None;
    }
    let stem = path.file_stem()?.to_str()?;
    let looks_like_uuid = stem.len() == 36
        && stem.matches('-').count() == 4
        && stem.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    looks_like_uuid.then(|| stem.to_string())
}

// ---------------------------------------------------------------------------
// 行解析
// ---------------------------------------------------------------------------

/// 取行首时间戳（毫秒）。
///
/// 三种来源三种写法，彼此都不兼容：
/// - WorkBuddy 桌面 / CLI（`WorkBuddy`）：`[9/15/2026, 6:19:48 PM.755]`（M/D/YYYY + 12 小时制
///   + AM/PM，方括号包住）；SDK 日志另用 RFC3339（`2026-09-16T16:20:31.523Z`，UTC）；
/// - 两个 CodeBuddy IDE（`Ide`）：`2026-09-17 10:28:26.730`（Y-M-D，无方括号，定长 23 字节，本地时间）；
/// - 插件宿主 agent 日志（`Agent`）：`[2026/9/27 13:27:37.109]`（Y/M/D + 24 小时制 + 毫秒，
///   方括号包住），见 [`agent_naive_datetime`]。
pub(crate) fn line_timestamp(line: &str, format: LogFormat) -> Option<i64> {
    let trimmed = line.trim_start();
    let naive = match format {
        LogFormat::WorkBuddy => {
            let head = trimmed.split_whitespace().next().unwrap_or_default();
            if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(head) {
                return Some(parsed.timestamp_millis());
            }
            let rest = trimmed.strip_prefix('[')?;
            let end = rest.find(']')?;
            let stamp = rest[..end].trim();
            NaiveDateTime::parse_from_str(stamp, BUSINESS_TS_FORMAT)
                .or_else(|_| NaiveDateTime::parse_from_str(stamp, BUSINESS_TS_ALT_FORMAT))
                .ok()?
        }
        LogFormat::Ide => {
            let head = std::str::from_utf8(trimmed.as_bytes().get(..IDE_TS_LEN)?).ok()?;
            NaiveDateTime::parse_from_str(head, IDE_TS_FORMAT).ok()?
        }
        LogFormat::Agent => agent_naive_datetime(trimmed)?,
    };
    // DST 回拨的那一小时是歧义的：取较早的一次，而不是丢掉这一行。
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|date| date.timestamp_millis())
}

/// 插件宿主 agent 日志的行首时间：`[2026/9/27 13:27:37.109]`（本地时间、Y/M/D、24 小时制、毫秒）。
///
/// 解析顺序（保守兜底：格式漂移时宁可慢一点，也不要整份日志静默零结果）：
/// 1. 方括号内文本按业务日志的**两种**写法尝试（`M/D/YYYY, h:mm:ss AM.mmm` 与
///    `Y/M/D H:M:S.mmm`）—— 扩展与 WorkBuddy 共用同一套写入器时会出现这两种；
/// 2. 否则按「日期 token + 时刻 token」解析：月/日/时都可能是一位数
///    （`2026/9/7 3:07:37.109`），所以不能按定长 23 字节切片（那是 IDE 格式的前提）；
/// 3. 时刻允许**省略毫秒**（`2026/9/27 13:27:37`），此时毫秒按 0 计。
pub(crate) fn agent_naive_datetime(line: &str) -> Option<NaiveDateTime> {
    let trimmed = line.trim_start();
    let bracketed = trimmed
        .strip_prefix('[')
        .and_then(|rest| rest.split(']').next())
        .map(str::trim)
        .filter(|stamp| !stamp.is_empty());
    if let Some(stamp) = bracketed {
        if let Ok(naive) = NaiveDateTime::parse_from_str(stamp, BUSINESS_TS_FORMAT) {
            return Some(naive);
        }
        if let Ok(naive) = NaiveDateTime::parse_from_str(stamp, BUSINESS_TS_ALT_FORMAT) {
            return Some(naive);
        }
    }
    let stamp = bracketed.unwrap_or(trimmed);
    let mut tokens = stamp.split_whitespace();
    let date = NaiveDate::parse_from_str(tokens.next()?, AGENT_TS_DATE_FORMAT).ok()?;
    let clock_token = tokens.next()?;
    let clock = NaiveTime::parse_from_str(clock_token, AGENT_TS_CLOCK_FORMAT)
        .or_else(|_| NaiveTime::parse_from_str(clock_token, AGENT_TS_CLOCK_FORMAT_NO_MS))
        .ok()?;
    Some(date.and_time(clock))
}

/// 官方给出的重置时刻（毫秒）。原文形如 `将在 2026-09-17 17:59:27 UTC+8 重置` /
/// `will reset at 2026-09-14 10:59:21 UTC+8,`。
///
/// 直接采用原文值（含原文声明的时区偏移），不自建窗口模型。hook payload 的
/// `last_assistant_message` 走同一个入口，保证两条通路的时刻口径一致。
pub(crate) fn parse_reset_at(line: &str) -> Option<i64> {
    for marker in RESET_MARKERS {
        let Some(index) = line.find(marker) else {
            continue;
        };
        let rest = &line[index + marker.len()..];
        let Some(naive) = parse_datetime_prefix(rest) else {
            continue;
        };
        let Some(offset) = parse_utc_offset(rest) else {
            continue;
        };
        return offset
            .from_local_datetime(&naive)
            .single()
            .map(|date| date.timestamp_millis());
    }
    None
}

/// 兼容新版提示形态的重置时刻解析：文本官方时刻 → ISO8601/RFC3339 → 结构化 `retryAfterMs`。
///
/// `base_ms` 是事件发生时刻（日志行时间 / 429 请求时刻），只在结构化相对时长
/// （`retryAfterMs`）时用作换算基准；文本里自带绝对时刻时仍以原文为准，绝不用基准去猜。
///
/// 新版客户端把限额错误做成结构化对象（`{"code":"RATE_LIMITED", "retryAfterMs": 3600000}`，
/// 与 `rateLimitOfError` 的取值口径一致）：文案可能不再出现「将在 … 重置」，但绝对恢复
/// 时刻仍可由「请求时刻 + 官方 retryAfterMs」唯一确定，与文本口径同样精确。
pub(crate) fn parse_reset_at_with_base(line: &str, base_ms: i64) -> Option<i64> {
    parse_reset_at(line)
        .or_else(|| parse_iso_reset_at(line))
        .or_else(|| parse_retry_after_ms(line).map(|ms| base_ms.saturating_add(ms)))
}

/// 文本里的 ISO8601 时刻：`... resets at 2026-09-14T10:59:21Z` / `+08:00`。
fn parse_iso_reset_at(line: &str) -> Option<i64> {
    for marker in RESET_MARKERS {
        let Some(index) = line.find(marker) else {
            continue;
        };
        let rest = line[index + marker.len()..].trim_start();
        let token: String = rest
            .chars()
            .take_while(|c| !c.is_whitespace() && *c != ',' && *c != '}' && *c != ')')
            .collect();
        if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(
            token.trim_matches(|c| c == '"' || c == '.' || c == ';'),
        ) {
            return Some(parsed.timestamp_millis());
        }
    }
    None
}

/// 结构化相对时长字段 `retryAfterMs`（JSON `"retryAfterMs": 3600000` / 日志 `retryAfterMs=3600000`）。
///
/// 只认毫秒字段（官方客户端错误对象里的字段名）；值必须是非负有限数，且不超过 30 天
/// （超过按异常处理，不拿它去算一个荒唐的恢复时刻）。取不到或形态不合法返回 None。
fn parse_retry_after_ms(line: &str) -> Option<i64> {
    const KEYS: [&str; 2] = ["retryAfterMs", "retry_after_ms"];
    const MAX_MS: i64 = 30 * 24 * 3600 * 1000;
    let lower = line.to_ascii_lowercase();
    for key in KEYS {
        let needle = key.to_ascii_lowercase();
        let mut search = 0;
        while let Some(offset) = lower[search..].find(&needle) {
            let index = search + offset;
            search = index + needle.len();
            // 键的左侧必须是字段边界（引号、空白、`{`、`,`)：避免 `xretryAfterMs` 误命中。
            if index > 0 {
                let prev = line.as_bytes()[index - 1];
                if prev.is_ascii_alphanumeric() || prev == b'_' {
                    continue;
                }
            }
            let recased = &line[index + key.len()..];
            let rest = recased.trim_start();
            // JSON 键尾引号 / 直接分隔符都接受：`"retryAfterMs": 123` 与 `retryAfterMs=123`。
            let rest = rest.strip_prefix('"').unwrap_or(rest).trim_start();
            let Some(rest) = rest.strip_prefix(':').or_else(|| rest.strip_prefix('=')) else {
                continue;
            };
            let rest = rest.trim_start();
            let digits: String = rest
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            let Ok(value) = digits.parse::<f64>() else {
                continue;
            };
            if !value.is_finite() || value < 0.0 {
                continue;
            }
            let ms = value.round() as i64;
            if ms > MAX_MS {
                continue;
            }
            return Some(ms);
        }
    }
    None
}

/// 一行文本最小命中的限额标记位置（字节索引）。
///
/// ASCII 标记大小写不敏感（`Rate limit exceeded` / `RATE_LIMITED` 均命中）；中文标记按原样。
/// 返回最早出现的位置（与旧实现 `message.find(marker)` 的字节口径一致，调用方用它做
/// 「限额句子是否在消息开头」的结构性校验）。
pub(crate) fn quota_marker_index(line: &str) -> Option<usize> {
    let lower = line.to_ascii_lowercase();
    QUOTA_MARKERS
        .iter()
        .filter_map(|marker| {
            if marker.is_ascii() {
                lower.find(marker.to_ascii_lowercase().as_str())
            } else {
                line.find(marker)
            }
        })
        .min()
}

/// 一行文本是否出现任一限额标记（粗筛与逐行解析共用，英文不区分大小写）。
pub(crate) fn is_quota_line(line: &str) -> bool {
    quota_marker_index(line).is_some()
}

/// 限额行自身携带的模型：`"modelId":"…"` / `"model":"…"` / `modelId=…` / `model=…`。
///
/// 只在归因链（requestId→model、会话最近模型、分类器兜底）都拿不到时使用；
/// 未知哨兵与非字段边界值一律不采纳（不猜）。
pub(crate) fn direct_model_from_line(line: &str) -> Option<String> {
    json_field(line, "modelId")
        .or_else(|| json_field(line, "model"))
        .or_else(|| field_model(line, "modelId="))
        .or_else(|| field_model(line, "model="))
        .filter(|model| known_model(model))
        .map(|model| model.trim().to_string())
}

/// 取前缀里的 `YYYY-MM-DD HH:MM:SS`。
pub(crate) fn parse_datetime_prefix(text: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(text.get(..19)?, "%Y-%m-%d %H:%M:%S").ok()
}

/// 解析文案里的 `UTC±H[:MM]` 偏移。
pub(crate) fn parse_utc_offset(text: &str) -> Option<FixedOffset> {
    let index = text.find("UTC")?;
    let rest = &text[index + 3..];
    let sign = match rest.as_bytes().first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let digits: String = rest[1..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == ':')
        .collect();
    let (hours, minutes) = match digits.split_once(':') {
        Some((hours, minutes)) => (hours.parse::<i32>().ok()?, minutes.parse::<i32>().ok()?),
        None => match digits.len() {
            1 | 2 => (digits.parse::<i32>().ok()?, 0),
            4 => (
                digits[..2].parse::<i32>().ok()?,
                digits[2..].parse::<i32>().ok()?,
            ),
            _ => return None,
        },
    };
    FixedOffset::east_opt(sign * (hours * 3600 + minutes * 60))
}

/// 取行尾 `(requestId/sessionId)`：32 位 hex 请求 id + 带连字符的 36 位会话 uuid。
///
/// 括号里那串 hex 是 **requestId，不是账号**；账号归因只能走会话 id。
pub(crate) fn request_pair(line: &str) -> Option<(String, String)> {
    let mut found = None;
    let mut search = 0;
    while let Some(offset) = line[search..].find('(') {
        let start = search + offset + 1;
        let Some(end) = line[start..].find(')') else {
            break;
        };
        if let Some((request, session)) = line[start..start + end].split_once('/') {
            if is_hex_id(request, 32) && is_hex_id(session, 36) {
                found = Some((request.to_string(), session.to_string()));
            }
        }
        search = start + end;
    }
    found
}

/// 鉴权行给出的账号 uid（顺序扫描时维护「事件前最近一次」）。
///
/// `uid=none` 是「无会话 / 未登录」的哨兵值，必须忽略。
///
/// `AuthMarker::ExtensionAny`（插件宿主 agent 日志）同时认两种鉴权行：同一份扩展代码在
/// 登录探测与 Pulse 生命周期两条路径各写一份，认哪种取决于当次激活顺序，只认一种会漏账号。
pub(crate) fn auth_uid(line: &str, auth: AuthMarker) -> Option<&str> {
    let hit = match auth {
        AuthMarker::None => return None,
        AuthMarker::AuthDoInitProbe => line.contains(CLI_AUTH_MARKER),
        AuthMarker::AuthSessionChanged => line.contains(IDE_AUTH_MARKER),
        AuthMarker::ExtensionAny => {
            line.contains(CLI_AUTH_MARKER) || line.contains(IDE_AUTH_MARKER)
        }
    };
    if !hit {
        return None;
    }
    let uid = field_after(line, "uid=")?;
    (!uid.eq_ignore_ascii_case("none")).then_some(uid)
}
