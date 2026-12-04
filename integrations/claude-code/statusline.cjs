#!/usr/bin/env node
"use strict";

const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { randomUUID } = require("node:crypto");
const { parseArgs } = require("node:util");

const windows = [["five_hour", "5h"], ["seven_day", "1w"]];
const maxInput = 1024 * 1024;

function readMeters(input, now) {
  const meters = [];
  for (const [key, id] of windows) {
    const reading = input?.rate_limits?.[key];
    const used = reading?.used_percentage;
    if (!Number.isFinite(used) || used < 0 || used > 100) continue;

    let reset = { kind: "unknown" };
    const seconds = reading.resets_at;
    if (Number.isSafeInteger(seconds) && seconds > 0 && seconds < 253402300800) {
      if (seconds * 1000 <= now) continue;
      reset = { kind: "at", at: new Date(seconds * 1000).toISOString() };
    }
    meters.push({
      id,
      label: id,
      kind: "rolling",
      limit: { kind: "ratio", remainingPercent: Number((100 - used).toFixed(6)) },
      reset,
    });
  }
  return meters;
}

function publish(output, accountId, meters, now) {
  let previous;
  try {
    previous = JSON.parse(fs.readFileSync(output, "utf8"));
  } catch (error) {
    if (error.code !== "ENOENT") throw error;
  }
  if (previous !== undefined) {
    if (previous?.schemaVersion !== 1 || previous.account?.id !== accountId ||
        previous.account.provider !== "claude-code") {
      throw new Error("output belongs to another source");
    }
    if (JSON.stringify(meters) === JSON.stringify(previous.meters)) return;
  }

  const observedAt = new Date(now).toISOString();
  const last = previous?.revision;
  const snapshot = {
    schemaVersion: 1,
    revision: Number.isSafeInteger(last) && last < Number.MAX_SAFE_INTEGER
      ? Math.max(now, last + 1)
      : now,
    account: { id: accountId, alias: "Claude Code", name: "Claude Code", provider: "claude-code" },
    source: "harness",
    status: "healthy",
    observedAt,
    attemptedAt: observedAt,
    retryAt: null,
    problem: null,
    meters,
  };
  fs.mkdirSync(path.dirname(output), { recursive: true, mode: 0o700 });
  const temp = output + "." + randomUUID() + ".tmp";
  try {
    fs.writeFileSync(temp, JSON.stringify(snapshot) + "\n", { flag: "wx", mode: 0o600 });
    fs.renameSync(temp, output);
  } finally {
    fs.rmSync(temp, { force: true });
  }
}

async function main() {
  const { values } = parseArgs({
    options: {
      account: { type: "string", default: "claude-code-local" },
      output: { type: "string" },
      forward: { type: "boolean" },
      help: { type: "boolean" },
    },
  });
  if (values.help) {
    console.log("node statusline.cjs [--account ID] [--output FILE] [--forward]");
    return;
  }
  if (!/^[a-z0-9][a-z0-9_-]{0,63}$/.test(values.account)) {
    throw new Error("invalid account ID");
  }
  const output = values.output ?? path.join(os.homedir(), ".quotamochi", "claude-code", values.account + ".json");
  let size = 0;
  const chunks = [];
  for await (const chunk of process.stdin) {
    if (values.forward) process.stdout.write(chunk);
    size += chunk.length;
    if (size <= maxInput) chunks.push(chunk);
    else if (!values.forward) break;
  }
  try {
    if (size > maxInput) throw new Error("status input exceeds 1 MiB");
    const input = JSON.parse(Buffer.concat(chunks).toString("utf8"));
    const now = Date.now();
    const meters = readMeters(input, now);
    if (meters.length) publish(output, values.account, meters, now);
    if (!values.forward) {
      const summary = meters.map((meter) => meter.id + " " + meter.limit.remainingPercent + "%");
      console.log("Claude Code | " + (summary.join(" | ") || "waiting for quota data"));
    }
  } catch (error) {
    console.error("QuotaMochi: could not update the Claude Code quota file.");
    if (!values.forward) process.exitCode = 1;
  }
}

main().catch(() => {
  console.error("QuotaMochi: invalid status-line arguments or input.");
  process.exitCode = 1;
});
