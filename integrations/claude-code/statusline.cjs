#!/usr/bin/env node
"use strict";

const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { createHash, randomUUID } = require("node:crypto");
const { parseArgs } = require("node:util");

const windows = [
  ["five_hour", "5h", "rolling"],
  ["seven_day", "1w", "periodic"],
];
const maxInput = 1024 * 1024;
const lockLimit = 3000;
const lockVersion = 2;
const metadataVersion = 1;
const choosingPattern = /^choosing\.([0-9a-f-]{36})$/;
const ticketPattern = /^ticket\.(\d{12})\.(\d+)\.([0-9a-f-]{36})$/;
const maxTicket = 999_999_999_999;

function readMeters(input, now) {
  const meters = [];
  for (const [key, id, kind] of windows) {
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
      kind,
      limit: { kind: "ratio", remainingPercent: Number((100 - used).toFixed(6)) },
      reset,
    });
  }
  return meters;
}

function sessionFingerprint(value) {
  if (typeof value !== "string" || value.length === 0) return null;
  return createHash("sha256")
    .update("quotamochi-statusline-session-v1\0")
    .update(value, "utf8")
    .digest("hex")
    .slice(0, 32);
}

// Claude Code exposes completed API duration for the current session but no
// per-window upstream timestamp. Forward progress is conservative evidence
// that a repeated percentage belongs to a newer observation.
function observationEvidence(input) {
  const duration = input?.cost?.total_api_duration_ms;
  if (!Number.isFinite(duration) || duration < 0) return null;
  const session = sessionFingerprint(input?.session_id);
  return session === null ? null : { session, duration };
}

function metadataPath(output) {
  return output + ".meta.json";
}

function lockPath(output) {
  return output + ".lock";
}

// Every writer owns at most one immutable transaction record in this directory.
// Names embed the creator's PID and a UUID, so two consecutive transactions can
// never share a path, not even after a crash and PID reuse.
function transactionDirectory(output) {
  return lockPath(output) + ".d";
}

function readMetadata(output, accountId) {
  let text;
  try {
    text = fs.readFileSync(metadataPath(output), "utf8");
  } catch {
    return null;
  }
  try {
    const metadata = JSON.parse(text);
    const session = metadata?.session;
    const duration = metadata?.apiDurationMs;
    if (metadata?.version !== metadataVersion || metadata.account !== accountId ||
        typeof metadata.observedAt !== "string") {
      return null;
    }
    if (session !== null && (typeof session !== "string" || !/^[0-9a-f]{32}$/.test(session))) {
      return null;
    }
    if (duration !== null && (!Number.isFinite(duration) || duration < 0)) return null;
    return metadata;
  } catch {
    return null;
  }
}

function writeAtomic(file, text) {
  const temp = file + "." + randomUUID() + ".tmp";
  try {
    fs.writeFileSync(temp, text, { flag: "wx", mode: 0o600 });
    fs.renameSync(temp, file);
  } finally {
    fs.rmSync(temp, { force: true });
  }
}

function writeMetadata(output, accountId, observedAt, evidence) {
  // Metadata only enables freshness on equal percentages. The snapshot remains
  // authoritative, so an interrupted or unwritable metadata write must not
  // prevent publishing it. An unrelated file at the sidecar path is kept.
  const file = metadataPath(output);
  try {
    const existing = JSON.parse(fs.readFileSync(file, "utf8"));
    if (existing?.version !== metadataVersion || existing.account !== accountId) return;
  } catch (error) {
    // A renamed sidecar is always complete. A malformed sidecar came from an
    // interrupted older write and is safe to replace; read failures are not.
    if (error.code !== "ENOENT" && !(error instanceof SyntaxError)) return;
  }
  try {
    writeAtomic(file, JSON.stringify({
      version: metadataVersion,
      account: accountId,
      observedAt,
      session: evidence?.session ?? null,
      apiDurationMs: evidence?.duration ?? null,
    }) + "\n");
  } catch {
    // Best effort.
  }
}

function hasNewEvidence(previous, metadata, evidence) {
  return Boolean(
    previous &&
    metadata &&
    evidence &&
    metadata.observedAt === previous.observedAt &&
    metadata.session === evidence.session &&
    Number.isFinite(metadata.apiDurationMs) &&
    evidence.duration > metadata.apiDurationMs
  );
}

function resetMetadataBaseline(output, accountId, previous, metadata, evidence) {
  if (!previous || !evidence || typeof previous.observedAt !== "string") return;
  if (
    metadata &&
    metadata.observedAt === previous.observedAt &&
    metadata.session === evidence.session &&
    Number.isFinite(metadata.apiDurationMs)
  ) {
    return;
  }
  writeMetadata(output, accountId, previous.observedAt, evidence);
}

function previousTime(previous) {
  if (typeof previous?.observedAt !== "string") return null;
  const parsed = Date.parse(previous.observedAt);
  return Number.isFinite(parsed) ? parsed : null;
}

function readSnapshot(output) {
  try {
    return { present: true, value: JSON.parse(fs.readFileSync(output, "utf8")) };
  } catch (error) {
    if (error.code === "ENOENT") return { present: false };
    throw error;
  }
}

// The pre-bakery lock format. It is only read, never created or deleted, so a
// paused process from an older version can never be raced by this one.
function validLegacyOwner(owner) {
  return Boolean(
    owner?.version === 1 &&
    Number.isSafeInteger(owner.pid) &&
    owner.pid > 0 &&
    typeof owner.token === "string" &&
    owner.token.length > 0
  );
}

function readLegacyOwner(lock) {
  try {
    fs.lstatSync(lock);
  } catch {
    return null;
  }
  try {
    const owner = JSON.parse(fs.readFileSync(lock, "utf8"));
    if (validLegacyOwner(owner)) return owner;
  } catch {
    // An unreadable legacy lock cannot be attributed. Its age is never used to
    // delete it, because a paused pre-bakery writer may still be about to act.
  }
  return null;
}

function processAlive(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return error.code === "EPERM";
  }
}

function readRecord(file) {
  try {
    return JSON.parse(fs.readFileSync(file, "utf8"));
  } catch {
    return null;
  }
}

function readCandidates(directory) {
  let names;
  try {
    names = fs.readdirSync(directory);
  } catch (error) {
    if (error.code === "ENOENT") return { tickets: [], choosing: [], changed: false };
    throw error;
  }
  const tickets = [];
  const choosing = [];
  let changed = false;
  for (const name of names) {
    const file = path.join(directory, name);
    const ticketMatch = ticketPattern.exec(name);
    if (ticketMatch) {
      const ticket = Number(ticketMatch[1]);
      const pid = Number(ticketMatch[2]);
      const token = ticketMatch[3];
      const record = readRecord(file);
      if (
        record?.version === lockVersion && record.role === "ticket" &&
        record.ticket === ticket && record.pid === pid &&
        record.token === token && Number.isSafeInteger(ticket) &&
        Number.isSafeInteger(pid) && pid > 0
      ) {
        tickets.push({ file, ticket, pid, token });
      }
      continue;
    }
    const choosingMatch = choosingPattern.exec(name);
    if (choosingMatch) {
      const token = choosingMatch[1];
      let record;
      try {
        record = JSON.parse(fs.readFileSync(file, "utf8"));
      } catch (error) {
        // The chooser was listed but vanished before this read, so a ticket
        // published in that window is absent from this listing. The caller
        // must retry with a fresh listing instead of ignoring the chooser.
        if (error.code === "ENOENT") changed = true;
        continue;
      }
      if (
        record?.version === lockVersion && record.role === "choosing" &&
        record.token === token && Number.isSafeInteger(record.pid) &&
        record.pid > 0
      ) {
        choosing.push({ file, pid: record.pid, token });
      }
    }
  }
  return { tickets, choosing, changed };
}

function removeDeadCandidates(candidates) {
  // Candidates are removed by their own never-reused path, and only when the
  // recorded PID is dead. A malformed record stays untouched; a live writer's
  // record can never be mistaken for a stale one because nothing is matched by
  // a reusable name such as the output prefix.
  for (const candidate of [...candidates.tickets, ...candidates.choosing]) {
    if (processAlive(candidate.pid)) continue;
    const record = readRecord(candidate.file);
    if (
      record?.version === lockVersion && record.pid === candidate.pid &&
      record.token === candidate.token
    ) {
      try {
        fs.rmSync(candidate.file, { force: true });
      } catch {
        // Another contender may have already removed this dead record.
      }
    }
  }
}

function nextTicket(tickets) {
  let highest = 0;
  for (const candidate of tickets) {
    if (candidate.ticket > highest) highest = candidate.ticket;
  }
  if (highest >= maxTicket) throw new Error("status-line lock ticket space exhausted");
  return highest + 1;
}

function ticketBlocks(tickets, mine) {
  for (const candidate of tickets) {
    if (candidate.pid === mine.pid && candidate.token === mine.token) continue;
    if (!processAlive(candidate.pid)) continue;
    if (
      candidate.ticket < mine.ticket ||
      (candidate.ticket === mine.ticket && candidate.token < mine.token)
    ) {
      return true;
    }
  }
  return false;
}

function chooserBlocks(choosing, token) {
  return choosing.some(
    (candidate) => candidate.token !== token && processAlive(candidate.pid)
  );
}

function legacyWriterAlive(output) {
  const owner = readLegacyOwner(lockPath(output));
  return owner !== null && processAlive(owner.pid);
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function monotonicNow() {
  return Number(process.hrtime.bigint()) / 1e6;
}

// Lamport's bakery algorithm over crash-recoverable files. A chooser publishes a
// complete marker before reading the maximum ticket, so a late scanner cannot
// hand out a smaller ticket and enter ahead of it. A ticket is then only admitted
// when no live older ticket, no live chooser, and no live pre-bakery writer exist.
// Markers reach their unique final names through an atomic rename, so a scanner
// never observes a partial record. If a listed chooser disappears before its
// content is read, the listing may predate the matching ticket, so the roster is
// considered changed and rescanned. The critical section only ever deletes the
// caller's own ticket path and writes the snapshot through an atomic rename, so a
// process paused before any of those steps can resume without invalidating a
// successor.
async function acquireOutputLock(output, options = {}) {
  const directory = transactionDirectory(output);
  const limit = Number.isFinite(options.timeoutMs) && options.timeoutMs >= 0
    ? options.timeoutMs
    : lockLimit;
  const deadline = monotonicNow() + limit;
  const token = randomUUID();
  const choosingFile = path.join(directory, "choosing." + token);
  let ticketFile = null;
  let entered = false;
  const readStableCandidates = async () => {
    for (;;) {
      const candidates = readCandidates(directory);
      if (!candidates.changed) return candidates;
      const remaining = deadline - monotonicNow();
      if (remaining <= 0) throw new Error("timed out waiting for another status-line writer");
      await sleep(Math.min(5 + Math.floor(Math.random() * 10), remaining));
    }
  };
  try {
    fs.mkdirSync(directory, { recursive: true, mode: 0o700 });
    writeAtomic(choosingFile, JSON.stringify({
      version: lockVersion,
      role: "choosing",
      pid: process.pid,
      token,
      startedAt: Date.now(),
    }) + "\n");

    let candidates = await readStableCandidates();
    removeDeadCandidates(candidates);
    candidates = await readStableCandidates();
    const ticket = nextTicket(candidates.tickets);
    ticketFile = path.join(
      directory,
      "ticket." + String(ticket).padStart(12, "0") + "." + process.pid + "." + token
    );
    writeAtomic(ticketFile, JSON.stringify({
      version: lockVersion,
      role: "ticket",
      ticket,
      pid: process.pid,
      token,
      startedAt: Date.now(),
    }) + "\n");
    fs.rmSync(choosingFile, { force: true });

    const mine = { ticket, pid: process.pid, token };
    for (;;) {
      let current = await readStableCandidates();
      removeDeadCandidates(current);
      current = await readStableCandidates();
      if (
        !ticketBlocks(current.tickets, mine) &&
        !chooserBlocks(current.choosing, token) &&
        !legacyWriterAlive(output)
      ) {
        entered = true;
        return { directory, token, ticketFile };
      }
      const remaining = deadline - monotonicNow();
      if (remaining <= 0) throw new Error("timed out waiting for another status-line writer");
      await sleep(Math.min(5 + Math.floor(Math.random() * 10), remaining));
    }
  } finally {
    if (!entered) {
      if (ticketFile !== null) {
        const record = readRecord(ticketFile);
        if (
          record?.version === lockVersion && record.pid === process.pid &&
          record.token === token
        ) {
          try {
            fs.rmSync(ticketFile, { force: true });
          } catch {
            // Best effort; the dead record is ignored by later writers.
          }
        }
      }
      try {
        fs.rmSync(choosingFile, { force: true });
      } catch {
        // Best effort; the dead record is ignored by later writers.
      }
    }
  }
}

function releaseOutputLock(info) {
  if (!info) return;
  const record = readRecord(info.ticketFile);
  if (
    record?.version === lockVersion && record.role === "ticket" &&
    record.pid === process.pid && record.token === info.token
  ) {
    try {
      fs.rmSync(info.ticketFile, { force: true });
    } catch {
      // This exact record is never reused; a later writer sees a dead PID.
    }
  }
}

async function withOutputLock(output, action, options) {
  const info = await acquireOutputLock(output, options);
  try {
    return await action();
  } finally {
    releaseOutputLock(info);
  }
}

async function publish(output, accountId, meters, now, evidence = null, options = {}) {
  fs.mkdirSync(path.dirname(output), { recursive: true, mode: 0o700 });
  return withOutputLock(output, async () => {
    const stored = readSnapshot(output);
    const previous = stored.present ? stored.value : null;
    if (stored.present) {
      if (previous?.schemaVersion !== 1 || previous?.account?.id !== accountId ||
          previous?.account?.provider !== "claude-code") {
        throw new Error("output belongs to another source");
      }
      const seen = previousTime(previous);
      // The age check and replacement share the per-output critical section, so
      // a slower, older status-line process cannot roll back a newer sample.
      if (seen !== null && now < seen) return false;
    }

    const sameMeters = previous !== null &&
      JSON.stringify(meters) === JSON.stringify(previous.meters);
    const metadata = previous !== null ? readMetadata(output, accountId) : null;
    if (sameMeters && !hasNewEvidence(previous, metadata, evidence)) {
      resetMetadataBaseline(output, accountId, previous, metadata, evidence);
      return false;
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
    writeAtomic(output, JSON.stringify(snapshot) + "\n");
    writeMetadata(output, accountId, observedAt, evidence);
    return true;
  }, options);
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
    if (meters.length) {
      await publish(output, values.account, meters, now, observationEvidence(input));
    }
    if (!values.forward) {
      const summary = meters.map((meter) => meter.id + " " + meter.limit.remainingPercent + "%");
      console.log("Claude Code | " + (summary.join(" | ") || "waiting for quota data"));
    }
  } catch (error) {
    console.error("QuotaMochi: could not update the Claude Code quota file.");
    if (!values.forward) process.exitCode = 1;
  }
}

if (require.main === module) {
  main().catch(() => {
    console.error("QuotaMochi: invalid status-line arguments or input.");
    process.exitCode = 1;
  });
}

module.exports = {
  acquireOutputLock,
  lockPath,
  metadataPath,
  observationEvidence,
  publish,
  readMeters,
  releaseOutputLock,
};
