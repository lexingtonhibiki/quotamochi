"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { spawnSync } = require("node:child_process");
const { test } = require("node:test");

const bridge = path.join(__dirname, "statusline.cjs");
const example = path.join(__dirname, "demo.cjs");

function fixture(t) {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), "quotamochi-bridge-"));
  t.after(() => fs.rmSync(directory, { recursive: true, force: true }));
  const output = path.join(directory, "quota.json");
  return {
    directory,
    output,
    read: () => JSON.parse(fs.readFileSync(output, "utf8")),
    run: (value, ...args) => spawnSync(process.execPath, [bridge, "--output", output, ...args], {
      input: typeof value === "string" ? value : JSON.stringify(value),
      encoding: "utf8",
    }),
  };
}

test("converts only reported rate limits and reset times, with no session data", (t) => {
  const f = fixture(t);
  const reset = Math.floor(Date.now() / 1000) + 7200;
  const result = f.run({
    session_id: "fixture-session",
    workspace: { current_dir: "fixture-private-path" },
    rate_limits: {
      five_hour: { used_percentage: 23.5, resets_at: reset },
      seven_day: { used_percentage: 100 },
      spend_limit: { used_percentage: 90 },
    },
  });
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /5h 76\.5% \| 1w 0%/);
  assert.equal(f.read().source, "harness");
  assert.deepEqual(f.read().meters, [
    { id: "5h", label: "5h", kind: "rolling", limit: { kind: "ratio", remainingPercent: 76.5 },
      reset: { kind: "at", at: new Date(reset * 1000).toISOString() } },
    { id: "1w", label: "1w", kind: "rolling", limit: { kind: "ratio", remainingPercent: 0 },
      reset: { kind: "unknown" } },
  ]);
  assert.doesNotMatch(JSON.stringify(f.read()), /fixture-|spend_limit/);
});

test("missing or expired windows never get filled with unrelated limits", (t) => {
  const f = fixture(t);
  assert.match(f.run({ context_window: { used_percentage: 60 } }).stdout, /waiting/);
  assert.equal(fs.existsSync(f.output), false);
  const prior = Math.floor(Date.now() / 1000) - 10;
  assert.equal(f.run({ rate_limits: {
    five_hour: { used_percentage: 20, resets_at: prior },
    seven_day: { used_percentage: 30 },
  } }).status, 0);
  assert.deepEqual(f.read().meters.map((meter) => meter.id), ["1w"]);
});

test("repeated, absent and malformed observations preserve the last reading", (t) => {
  const f = fixture(t);
  const valid = { rate_limits: { five_hour: { used_percentage: 15 } } };
  assert.equal(f.run(valid, "--account", "claude-work").status, 0);
  const initial = f.read();
  assert.equal(initial.account.id, "claude-work");
  assert.equal(f.run(valid, "--account", "claude-work").status, 0);
  assert.equal(f.run({}).status, 0);
  assert.equal(f.run("invalid JSON").status, 1);
  assert.equal(f.run(valid, "--account", "../invalid").status, 1);
  assert.equal(f.run(valid, "--account", "claude-other").status, 1);
  assert.deepEqual(f.read(), initial);
});

test("forward preserves the existing status line even if publishing fails", (t) => {
  const f = fixture(t);
  const input = ' { "rate_limits": { "five_hour": { "used_percentage": 25 } } }\r\n';
  const result = f.run(input, "--forward");
  assert.equal(result.status, 0);
  assert.equal(result.stdout, input);
  assert.equal(f.read().meters[0].limit.remainingPercent, 75);
  fs.unlinkSync(f.output);
  fs.mkdirSync(f.output);
  const failed = f.run(input, "--forward");
  assert.equal(failed.status, 0);
  assert.equal(failed.stdout, input);
  assert.match(failed.stderr, /could not update/);
});

test("does not replace a file owned by another program", (t) => {
  const f = fixture(t);
  const original = "user configuration";
  fs.writeFileSync(f.output, original);
  const result = f.run({ rate_limits: { five_hour: { used_percentage: 20 } } });
  assert.equal(result.status, 1);
  assert.equal(fs.readFileSync(f.output, "utf8"), original);
});

test("real aqd accepts the example and returns provider-scoped quota", {
  skip: !process.env.AQD_TEST_EXECUTABLE && "set AQD_TEST_EXECUTABLE to the dev aqd binary",
}, (t) => {
  const f = fixture(t);
  const demo = spawnSync(process.execPath, [example], { encoding: "utf8" });
  assert.equal(demo.status, 0, demo.stderr);
  assert.equal(f.run(demo.stdout).status, 0);
  const aqd = (...args) => {
    const proc = spawnSync(process.env.AQD_TEST_EXECUTABLE, [...args, "--json"], {
      encoding: "utf8",
      env: { ...process.env, AI_QUOTA_PROFILE_DIR: f.directory },
    });
    assert.equal(proc.status, 0, proc.stdout + proc.stderr);
    return JSON.parse(proc.stdout);
  };
  const added = aqd("harness", "add", "--id", "claude-code-local", "--name", "Claude Code",
    "--provider", "claude-code", "--file", f.output, "--protocol", "quota-snapshot-v1");
  assert.equal(added.changed, true);
  const reading = aqd("quota", "list", "--provider", "claude-code").accounts[0];
  assert.deepEqual(reading.meters.map((meter) => meter.limit.remainingPercent), [67, 49]);
  assert.equal(reading.status, "healthy");
  assert.deepEqual(aqd("quota", "list", "--provider", "opencode-go").accounts, []);
  assert.equal(aqd("account", "list").revision, added.revision);
});
