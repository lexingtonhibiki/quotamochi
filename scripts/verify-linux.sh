#!/bin/sh
set -eu

python3 - "${1:-target/release}" <<'PY'
from datetime import datetime, timedelta, timezone
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import sys

bin_dir = Path(sys.argv[1]).resolve()
fixtures = Path("crates/quota-adapters/tests/fixtures/display/ledger-snapshots.v1.json")

with TemporaryDirectory(prefix="quotamochi-test-") as folder:
    env = {**os.environ, "AI_QUOTA_PROFILE_DIR": folder}

    def run(binary, *args):
        return subprocess.check_output([bin_dir / binary, *args], env=env, text=True)

    assert run("ai-quota-tui", "--demo", "--once").startswith("QuotaMochi TUI [Mock] (8 accounts")
    assert json.loads(run("aqd", "account", "list", "--json"))["accounts"] == []

    sample = json.loads(fixtures.read_text("utf-8"))[0]
    sample["account"].update(id="qa-linux", provider="harness")
    now = datetime.now(timezone.utc)
    sample["observedAt"] = sample["attemptedAt"] = now.isoformat()
    sample["meters"] = [sample["meters"][0]]
    sample["meters"][0]["reset"]["at"] = (now + timedelta(days=3)).isoformat()
    snapshot = Path(folder) / "quota.json"
    snapshot.write_text(json.dumps(sample), encoding="utf-8")

    created = json.loads(run("aqd", "harness", "add", "--id", "qa-linux",
                             "--name", "Linux fixture", "--file", str(snapshot), "--json"))
    assert created["ok"] and created["changed"]
    assert json.loads(run("aqd", "account", "list", "--json"))["accounts"][0]["id"] == "qa-linux"
    report = run("ai-quota-tui", "--once")
    assert report.startswith("QuotaMochi TUI [Configured] (1 accounts"), report
    assert "qa-linux" in report and "23%" in report, report
    print("PASS demo, account setup, and shared CLI/TUI quota profile")
PY
