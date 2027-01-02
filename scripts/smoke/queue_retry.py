#!/usr/bin/env python3
r"""release-smoke 的「排队取消」自动重试（防 GitHub 托管 runner 排队 15 分钟被取消）。

背景：2027-01-02 的 v0.10.27 验收中，`desktop-macos` 连续两次在 `macos-latest`
队列等待 15 分钟，尚未分配到 runner 就被 GitHub 取消（`conclusion=cancelled`、
`runner_name` 为空、steps 为空），导致 `macos.json` 缺失、triage 误判 FAIL。
人工单 job 重跑后立刻拿到 runner 并通过。本脚本把这一步自动化。

只重试**排队超时取消**，不碰真实失败：

| 判据 | 说明 |
|---|---|
| `conclusion == cancelled` | 仅取消态 |
| job 名在 `RETRYABLE_JOBS` | 只重试 5 个形态验收 job，不碰 `preflight` / `triage` |
| `runner_name` 为空 | 从未分配到 runner（已上 runner 再被取消不算排队） |
| 没有实质步骤 | 只可能有 `Set up job` / `Complete job` |
| `run_attempt < max_attempt` | 默认最多重试 3 次（attempt 1→4），防风暴 |
| `MAX_JOBS_PER_RUN` | 单次 run 最多重试 2 个 job |
| `MAX_RUN_AGE_HOURS` | 只处理 6 小时内的 run，避免误碰历史 run |

与现有 `dispose.py` 的分工：`dispose.py` 处理 A–J 类**产品/产物失败**且
`run_attempt >= 2` 一律不重跑；本脚本只处理**基础设施排队取消**，与 A–J 不重叠。
重跑单个 job 后 GitHub 会自动重跑依赖它的 `triage`，刷新 Release 正文结论区块。

用法
----
    # CI（workflow_run / schedule 触发）
    python3 scripts/smoke/queue_retry.py --repo owner/repo --run-id 12345 --out "$GITHUB_STEP_SUMMARY"

    # 不指定 --run-id 时自动定位最近 6 小时内的 release-smoke 失败 run
    python3 scripts/smoke/queue_retry.py --repo owner/repo

    # 演练：只打印将要执行的 gh 命令，不发任何请求
    python3 scripts/smoke/queue_retry.py --repo owner/repo --run-id 12345 --dry-run

    # 离线自测（不跑 gh）
    python3 scripts/smoke/queue_retry.py --selftest

退出码：0 = 无需重试 / 重试已发出 / 重试失败（不阻断 CI）；2 = 用法错误。
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import os
import subprocess
import sys
from typing import Any, Callable, Sequence

RETRYABLE_JOBS: frozenset[str] = frozenset(
    {"desktop-windows", "desktop-macos", "desktop-linux", "npm-cli", "container-docker"}
)
SETUP_STEP_NAMES: frozenset[str] = frozenset({"Set up job", "Complete job"})
DEFAULT_MAX_ATTEMPT = 4  # attempt 1 + 最多 3 次重试
DEFAULT_MAX_JOBS = 2
DEFAULT_MAX_AGE_HOURS = 6
WORKFLOW_NAME = "release-smoke"


def is_queue_cancelled(job: dict[str, Any]) -> bool:
    """判断一个 job 是否属于「排队超时被 GitHub 取消」（纯函数）。"""
    if job.get("conclusion") != "cancelled":
        return False
    if job.get("name") not in RETRYABLE_JOBS:
        return False
    if job.get("runner_name"):
        return False
    steps = job.get("steps") or []
    meaningful = [
        step for step in steps if isinstance(step, dict) and step.get("name") not in SETUP_STEP_NAMES
    ]
    return len(meaningful) == 0


def plan_retries(
    run: dict[str, Any],
    jobs: Sequence[dict[str, Any]],
    *,
    max_attempt: int = DEFAULT_MAX_ATTEMPT,
    max_jobs: int = DEFAULT_MAX_JOBS,
) -> list[dict[str, Any]]:
    """按闸门筛选该 run 需要重跑的排队取消 job；运行中的 run 一律不处理。"""
    if run.get("status") != "completed":
        return []
    if run.get("name") and run["name"] != WORKFLOW_NAME:
        return []
    try:
        attempt = int(run.get("run_attempt") or 1)
    except (TypeError, ValueError):
        attempt = 1
    if attempt >= max_attempt:
        return []
    candidates = [job for job in jobs if is_queue_cancelled(job)]
    candidates.sort(key=lambda job: str(job.get("name") or ""))
    return [
        {
            "id": job.get("id"),
            "name": job.get("name"),
            "reason": "排队超时取消（未分配 runner、无实质步骤）",
        }
        for job in candidates[:max_jobs]
    ]


def parse_created_at(text: str | None) -> dt.datetime | None:
    if not text:
        return None
    try:
        return dt.datetime.fromisoformat(text.replace("Z", "+00:00"))
    except ValueError:
        return None


def run_gh(
    args: Sequence[str],
    *,
    runner: Callable[[Sequence[str]], subprocess.CompletedProcess[str]] | None = None,
) -> tuple[int, str, str]:
    """统一走 `gh` CLI；不把凭据拼进参数或日志。"""
    exec_runner = runner or (lambda cmd: subprocess.run(cmd, capture_output=True, text=True, check=False))
    try:
        proc = exec_runner(["gh", *args])
    except (OSError, subprocess.SubprocessError) as error:
        return 1, "", str(error)
    return proc.returncode, proc.stdout.strip(), proc.stderr.strip()


def api_json(
    endpoint: str,
    *,
    runner: Callable[[Sequence[str]], subprocess.CompletedProcess[str]] | None = None,
) -> Any:
    code, out, err = run_gh(["api", endpoint], runner=runner)
    if code != 0:
        raise RuntimeError(f"gh api {endpoint} 失败（exit={code}）：{err[:300]}")
    return json.loads(out)


def find_latest_run(
    repo: str,
    *,
    runner: Callable[[Sequence[str]], subprocess.CompletedProcess[str]] | None = None,
) -> dict[str, Any] | None:
    code, out, err = run_gh(
        [
            "run",
            "list",
            "--workflow",
            f"{WORKFLOW_NAME}.yml",
            "--limit",
            "8",
            "--json",
            "databaseId,status,conclusion,createdAt,runAttempt",
        ],
        runner=runner,
    )
    if code != 0:
        raise RuntimeError(f"gh run list 失败（exit={code}）：{err[:300]}")
    rows = json.loads(out or "[]")
    for row in rows:
        if row.get("status") == "completed" and row.get("conclusion") in ("failure", "cancelled"):
            return {
                "id": row["databaseId"],
                "name": WORKFLOW_NAME,
                "status": "completed",
                "run_attempt": row.get("runAttempt") or 1,
                "created_at": row.get("createdAt"),
            }
    return None


def execute(
    repo: str,
    run_id: int | None,
    *,
    max_attempt: int,
    max_jobs: int,
    max_age_hours: int,
    dry_run: bool,
    out_path: str | None,
    runner: Callable[[Sequence[str]], subprocess.CompletedProcess[str]] | None = None,
) -> dict[str, Any]:
    report: dict[str, Any] = {
        "repo": repo,
        "runId": run_id,
        "maxAttempt": max_attempt,
        "dryRun": dry_run,
        "skipped": [],
        "retried": [],
        "errors": [],
    }
    try:
        if run_id is None:
            latest = find_latest_run(repo, runner=runner)
            if not latest:
                report["skipped"].append("最近没有失败的 release-smoke run")
                return report
            run_id = int(latest["id"])
            report["runId"] = run_id
        run = api_json(f"/repos/{repo}/actions/runs/{run_id}", runner=runner)
        created = parse_created_at(run.get("created_at"))
        if created is not None:
            age_hours = (dt.datetime.now(dt.timezone.utc) - created).total_seconds() / 3600
            if age_hours > max_age_hours:
                report["skipped"].append(f"run 已超过 {max_age_hours} 小时（{age_hours:.1f}h）")
                return report
        jobs_payload = api_json(
            f"/repos/{repo}/actions/runs/{run_id}/jobs?per_page=50", runner=runner
        )
        jobs = jobs_payload.get("jobs") or []
        plan = plan_retries(run, jobs, max_attempt=max_attempt, max_jobs=max_jobs)
        if not plan:
            report["skipped"].append(
                f"无排队取消的 job（status={run.get('status')}, attempt={run.get('run_attempt')}）"
            )
            return report
        for item in plan:
            cmd = ["api", "-X", "POST", f"/repos/{repo}/actions/jobs/{item['id']}/rerun"]
            if dry_run:
                report["retried"].append({**item, "command": "gh " + " ".join(cmd), "dryRun": True})
                continue
            code, _out, err = run_gh(cmd, runner=runner)
            if code == 0:
                report["retried"].append({**item, "ok": True})
            else:
                report["errors"].append(f"{item['name']}: {err[:300]}")
    except (RuntimeError, ValueError, json.JSONDecodeError) as error:
        report["errors"].append(str(error))

    lines = ["### release-smoke 排队重试", ""]
    if report["skipped"]:
        lines.extend(f"- 跳过：{item}" for item in report["skipped"])
    for item in report["retried"]:
        lines.append(
            f"- 重跑 `{item['name']}`（job {item['id']}）：{item.get('command') or '已发出'}"
        )
    for item in report["errors"]:
        lines.append(f"- 错误：{item}")
    if out_path:
        parent = os.path.dirname(os.path.abspath(out_path))
        if parent:
            os.makedirs(parent, exist_ok=True)
        with open(out_path, "a", encoding="utf-8") as handle:
            handle.write("\n".join(lines) + "\n")
    return report


def selftest() -> None:
    def job(
        name: str,
        *,
        job_id: int = 1,
        conclusion: str = "cancelled",
        runner_name: str | None = None,
        steps: list[dict[str, str]] | None = None,
    ) -> dict[str, Any]:
        return {
            "id": job_id,
            "name": name,
            "conclusion": conclusion,
            "runner_name": runner_name,
            "steps": steps if steps is not None else [],
        }

    assert is_queue_cancelled(job("desktop-macos"))
    assert is_queue_cancelled(
        job("desktop-macos", steps=[{"name": "Set up job"}, {"name": "Complete job"}])
    )
    assert not is_queue_cancelled(job("desktop-macos", conclusion="success"))
    assert not is_queue_cancelled(job("desktop-macos", runner_name="GitHub Actions 123"))
    assert not is_queue_cancelled(
        job("desktop-macos", steps=[{"name": "验收驱动（恒 exit 0）"}])
    )
    assert not is_queue_cancelled(job("triage"))
    assert not is_queue_cancelled(job("preflight"))

    run = {"status": "completed", "name": WORKFLOW_NAME, "run_attempt": 1}
    jobs = [
        job("desktop-macos", job_id=101),
        job("desktop-windows", job_id=102, conclusion="success"),
        job("npm-cli", job_id=103),
        job("triage", job_id=104),
    ]
    plan = plan_retries(run, jobs)
    assert [item["name"] for item in plan] == ["desktop-macos", "npm-cli"], plan
    assert plan_retries({**run, "run_attempt": 4}, jobs) == []
    assert plan_retries({**run, "status": "in_progress"}, jobs) == []
    assert plan_retries({**run, "name": "build"}, jobs) == []
    assert len(plan_retries(run, jobs, max_jobs=1)) == 1

    calls: list[list[str]] = []

    def fake_runner(cmd: Sequence[str]) -> subprocess.CompletedProcess[str]:
        calls.append(list(cmd))
        if cmd[1:3] == ["api", "/repos/o/r/actions/runs/1"]:
            return subprocess.CompletedProcess(cmd, 0, json.dumps({**run, "created_at": "2027-01-02T10:00:00Z"}), "")
        if cmd[1:3] == ["api", "/repos/o/r/actions/runs/1/jobs?per_page=50"]:
            return subprocess.CompletedProcess(cmd, 0, json.dumps({"jobs": jobs}), "")
        return subprocess.CompletedProcess(cmd, 0, "", "")

    plan_out = execute("o/r", 1, max_attempt=4, max_jobs=2, max_age_hours=6, dry_run=False,
                       out_path=None, runner=fake_runner)
    assert [item["id"] for item in plan_out["retried"]] == [101, 103], plan_out
    assert all(call[1:4] == ["api", "-X", "POST"] for call in calls if "-X" in call)
    calls.clear()
    dry = execute("o/r", 1, max_attempt=4, max_jobs=2, max_age_hours=6, dry_run=True,
                  out_path=None, runner=fake_runner)
    assert dry["retried"][0]["dryRun"] is True
    assert not any("-X" in call for call in calls), "dry-run 不得发出 POST"
    print("self-test passed")


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", default=os.environ.get("GITHUB_REPOSITORY", ""), help="owner/repo")
    parser.add_argument("--run-id", type=int, default=None, help="release-smoke run id")
    parser.add_argument("--max-attempt", type=int, default=DEFAULT_MAX_ATTEMPT)
    parser.add_argument("--max-jobs", type=int, default=DEFAULT_MAX_JOBS)
    parser.add_argument("--max-age-hours", type=int, default=DEFAULT_MAX_AGE_HOURS)
    parser.add_argument("--dry-run", action="store_true", help="只打印将执行的 gh 命令")
    parser.add_argument("--out", default=None, help="追加写入 step summary 的路径")
    parser.add_argument("--json-out", default=None, help="输出结构化报告 JSON")
    parser.add_argument("--selftest", action="store_true", help="离线自测")
    args = parser.parse_args(argv)

    if args.selftest:
        selftest()
        return 0
    if not args.repo:
        parser.error("缺少 --repo（或 GITHUB_REPOSITORY）")

    report = execute(
        args.repo,
        args.run_id,
        max_attempt=args.max_attempt,
        max_jobs=args.max_jobs,
        max_age_hours=args.max_age_hours,
        dry_run=args.dry_run,
        out_path=args.out,
    )
    if args.json_out:
        parent = os.path.dirname(os.path.abspath(args.json_out))
        if parent:
            os.makedirs(parent, exist_ok=True)
        with open(args.json_out, "w", encoding="utf-8") as handle:
            json.dump(report, handle, ensure_ascii=False, indent=2)
            handle.write("\n")
    print(json.dumps(report, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())
