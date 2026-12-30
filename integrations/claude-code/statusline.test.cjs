"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { spawn, spawnSync } = require("node:child_process");
const { test } = require("node:test");
const {
  acquireOutputLock,
  lockPath,
  metadataPath,
  observationEvidence,
  publish,
  readMeters,
  releaseOutputLock,
} = require("./statusline.cjs");

const bridge = path.join(__dirname, "statusline.cjs");
const example = path.join(__dirname, "demo.cjs");
const started = Date.UTC(2026, 11, 4, 12, 0, 0);
const session = "fixture-session-for-freshness";
const fingerprint = require("node:crypto").createHash("sha256")
  .update("quotamochi-statusline-session-v1\0")
  .update(session, "utf8")
  .digest("hex")
  .slice(0, 32);

function metersAt(used) {
  return readMeters({ rate_limits: { five_hour: { used_percentage: used } } }, started);
}

function ownerRecord(pid, token = "fixture-token") {
  return JSON.stringify({ version: 1, pid, token, startedAt: started }) + "\n";
}

function deadPid() {
  return spawnSync(process.execPath, ["-e", "process.exit(0)"]).pid;
}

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
    { id: "1w", label: "1w", kind: "periodic", limit: { kind: "ratio", remainingPercent: 0 },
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

test("out-of-order publishers keep the newest observation and meters", async (t) => {
  const f = fixture(t);
  const first = metersAt(40);
  const second = readMeters({ rate_limits: { five_hour: {
    used_percentage: 35, resets_at: Math.floor((started + 5000) / 1000) + 7200,
  } } }, started + 5000);
  await publish(f.output, "claude-code-local", first, started);
  await publish(f.output, "claude-code-local", second, started + 5000);
  assert.equal(await publish(f.output, "claude-code-local", first, started), false);
  const stored = f.read();
  assert.equal(stored.observedAt, new Date(started + 5000).toISOString());
  assert.deepEqual(stored.meters, second);
  assert.equal(stored.revision, started + 5000);
});

test("a coordinated second process cannot publish an older observation", async (t) => {
  const f = fixture(t);
  const newer = metersAt(10);
  const older = metersAt(60);
  await publish(f.output, "claude-code-local", newer, started + 5000);
  const before = f.read();
  const startedMarker = path.join(f.directory, "started");
  const lock = await acquireOutputLock(f.output, { timeoutMs: 0 });
  const script = [
    "const fs = require('node:fs');",
    "const { publish } = require(process.argv[1]);",
    "fs.writeFileSync(process.argv[4], 'ready');",
    "publish(process.argv[2], 'claude-code-local', JSON.parse(process.argv[5]),",
    "  Number(process.argv[3]), null, { timeoutMs: 5000 })",
    "  .then((changed) => process.stdout.write(String(changed)));",
  ].join("\n");
  const child = spawn(process.execPath, ["-e", script, bridge, f.output, String(started),
    startedMarker, JSON.stringify(older)], { stdio: ["ignore", "pipe", "pipe"] });
  const output = [];
  child.stdout.on("data", (chunk) => output.push(chunk));
  try {
    for (let tries = 0; tries < 200 && !fs.existsSync(startedMarker); tries += 1) {
      await new Promise((resolve) => setTimeout(resolve, 5));
    }
    assert.equal(fs.existsSync(startedMarker), true);
    assert.deepEqual(f.read(), before);
  } finally {
    releaseOutputLock(lock);
  }
  const code = await new Promise((resolve) => child.on("exit", resolve));
  assert.equal(code, 0);
  assert.equal(Buffer.concat(output).toString("utf8"), "false");
  assert.deepEqual(f.read(), before);
});

test("equal percentages need same-session API progress, not a prompt ID", async (t) => {
  const f = fixture(t);
  const meters = metersAt(25);
  const evidence = (duration, prompt = "prompt-a") => ({
    session_id: session, prompt_id: prompt, cost: { total_api_duration_ms: duration },
  });
  const merged = (input) => ({
    rate_limits: { five_hour: { used_percentage: 25 } },
    ...input,
  });
  const options = { timeoutMs: 1000 };
  assert.equal(await publish(f.output, "claude-code-local", meters, started,
    observationEvidence(merged(evidence(100))), options), true);
  const initial = f.read();
  const metadata = () => JSON.parse(fs.readFileSync(metadataPath(f.output), "utf8"));
  assert.equal(metadata().apiDurationMs, 100);
  assert.equal(metadata().session, fingerprint);
  assert.doesNotMatch(JSON.stringify(metadata()), /fixture-session-for-freshness|prompt-a/);

  assert.equal(await publish(f.output, "claude-code-local", meters, started + 1000,
    observationEvidence(merged(evidence(100, "prompt-b"))), options), false);
  assert.deepEqual(f.read(), initial);

  assert.equal(await publish(f.output, "claude-code-local", meters, started + 2000,
    observationEvidence(merged(evidence(250, "prompt-b"))), options), true);
  const current = f.read();
  assert.equal(current.observedAt, new Date(started + 2000).toISOString());
  assert.deepEqual(current.meters, initial.meters);
  assert.equal(metadata().apiDurationMs, 250);
  assert.deepEqual(fs.readdirSync(f.directory).filter((name) => name.endsWith(".tmp")), []);
});

test("missing or interrupted metadata preserves the observation and recovers", async (t) => {
  const f = fixture(t);
  const meters = metersAt(30);
  const options = { timeoutMs: 1000 };
  await publish(f.output, "claude-code-local", meters, started);
  const initial = f.read();

  fs.writeFileSync(metadataPath(f.output), '{"version":1,"account":"claude-code-local",');
  assert.equal(await publish(f.output, "claude-code-local", meters, started + 1000), false);
  assert.deepEqual(f.read(), initial);

  const evidence = { session: fingerprint, duration: 5 };
  assert.equal(await publish(f.output, "claude-code-local", meters, started + 2000,
    evidence, options), false);
  assert.equal(JSON.parse(fs.readFileSync(metadataPath(f.output), "utf8")).apiDurationMs, 5);
  assert.deepEqual(f.read(), initial);

  fs.unlinkSync(metadataPath(f.output));
  assert.equal(await publish(f.output, "claude-code-local", meters, started + 3000,
    evidence, options), false);
  assert.deepEqual(f.read(), initial);
});

test("lock contention is bounded and only dead tickets are reclaimed", async (t) => {
  const f = fixture(t);
  const directory = lockPath(f.output) + ".d";
  fs.mkdirSync(directory, { recursive: true });

  const liveTicket = 1;
  const liveToken = "11111111-1111-4111-8111-111111111111";
  const live = path.join(directory,
    "ticket." + String(liveTicket).padStart(12, "0") + "." + process.pid + "." + liveToken);
  fs.writeFileSync(live, JSON.stringify({
    version: 2, role: "ticket", ticket: liveTicket, pid: process.pid, token: liveToken,
    startedAt: started,
  }) + "\n");
  fs.utimesSync(live, new Date(started), new Date(started));
  await assert.rejects(
    publish(f.output, "claude-code-local", metersAt(20), started, null, { timeoutMs: 50 }),
    /timed out/,
  );
  assert.equal(fs.existsSync(live), true);
  assert.equal(JSON.parse(fs.readFileSync(live, "utf8")).token, liveToken);
  fs.rmSync(live, { force: true });

  const deadTicket = 2;
  const deadToken = "22222222-2222-4222-8222-222222222222";
  const deadOwner = deadPid();
  const dead = path.join(directory,
    "ticket." + String(deadTicket).padStart(12, "0") + "." + deadOwner + "." + deadToken);
  fs.writeFileSync(dead, JSON.stringify({
    version: 2, role: "ticket", ticket: deadTicket, pid: deadOwner, token: deadToken,
    startedAt: started,
  }) + "\n");
  fs.utimesSync(dead, new Date(started), new Date(started));
  await publish(f.output, "claude-code-local", metersAt(20), started + 1000,
    null, { timeoutMs: 1000 });
  assert.equal(f.read().meters[0].limit.remainingPercent, 80);
  assert.equal(fs.existsSync(dead), false);
  assert.deepEqual(fs.readdirSync(directory), []);
});

test("legacy lock files are preserved and different outputs stay independent", async (t) => {
  const f = fixture(t);
  const other = path.join(f.directory, "other.json");
  const legacy = lockPath(f.output);
  const abandoned = ownerRecord(deadPid(), "legacy-dead-token");
  const held = await acquireOutputLock(other, { timeoutMs: 0 });
  try {
    fs.writeFileSync(legacy, "user configuration");
    fs.utimesSync(legacy, new Date(started), new Date(started));
    await publish(f.output, "claude-code-local", metersAt(10), started, null, { timeoutMs: 0 });
    assert.equal(f.read().meters[0].limit.remainingPercent, 90);
    assert.equal(fs.readFileSync(legacy, "utf8"), "user configuration");

    const malformed = '{"version":1,"pid":';
    fs.writeFileSync(legacy, malformed);
    fs.utimesSync(legacy, new Date(started + 1000), new Date(started + 1000));
    await publish(f.output, "claude-code-local", metersAt(15), started + 1000,
      null, { timeoutMs: 0 });
    assert.equal(f.read().meters[0].limit.remainingPercent, 85);
    assert.equal(fs.readFileSync(legacy, "utf8"), malformed);

    fs.writeFileSync(legacy, abandoned);
    fs.utimesSync(legacy, new Date(started + 2000), new Date(started + 2000));
    await publish(f.output, "claude-code-local", metersAt(20), started + 2000,
      null, { timeoutMs: 0 });
    assert.equal(f.read().meters[0].limit.remainingPercent, 80);
    assert.equal(fs.readFileSync(legacy, "utf8"), abandoned);

    assert.equal(fs.existsSync(other), false);
  } finally {
    releaseOutputLock(held);
  }
  assert.equal(fs.readFileSync(legacy, "utf8"), abandoned);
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
