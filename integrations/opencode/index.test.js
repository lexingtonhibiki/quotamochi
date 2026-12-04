import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import plugin, { classify, executables, readQuota } from "./index.js";

async function load(aqdPath) {
  let tool;
  let command;
  let prompt;
  await plugin.setup({
    options: { aqdPath },
    tool: { transform: (register) => register({ add: (value) => { tool = value; } }) },
    command: { transform: (register) => register({ add: (value) => { command = value; } }) },
    session: { prompt: (value) => { prompt = value; } },
  });
  return { tool, command, lastPrompt: () => prompt };
}

function exitError(code, stdout = "", shellCode = 1) {
  const error = new Error(`exited with ${shellCode}`);
  error.code = shellCode;
  error.stdout = stdout;
  if (code) error.diagnostic = code;
  return error;
}

function synthetic(calls, behavior) {
  return async (file, args) => {
    calls.push({ file, args });
    return behavior(file, args);
  };
}

test("registers the slash command and uses the provider-scoped tool", async () => {
  const { tool, command, lastPrompt } = await load();
  assert.equal(tool.name, "quotamochi_opencode_go");
  assert.equal(command.name, "quotamochi");
  await command.execute({ sessionID: "fixture", prompt: {}, delivery: "queue" });
  assert.equal(lastPrompt().sessionID, "fixture");
  assert.match(lastPrompt().text, /quotamochi_opencode_go/);
});

test("an absent executable gives installation guidance", async (t) => {
  const root = await mkdtemp(join(tmpdir(), "quotamochi-opencode-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const { tool } = await load(join(root, "missing-aqd"));
  const result = await tool.execute({}, {});
  assert.match(result.content, /aqdPath/);
  assert.match(result.content, /--provider opencode-go --auth local/);
  assert.match(result.content, /--auth env --key-env VARIABLE_NAME/);
});

test("an old default executable falls through to the new one on PATH", async (t) => {
  const root = await mkdtemp(join(tmpdir(), "quotamochi-opencode-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const oldDefault = join(root, "Programs", "QuotaMochi", "aqd.exe");
  await mkdir(join(root, "Programs", "QuotaMochi"), { recursive: true });
  await writeFile(oldDefault, "synthetic old default");
  const candidates = executables("", "win32", { LOCALAPPDATA: root });
  assert.deepEqual(candidates, [oldDefault, "aqd.exe"]);
  assert.deepEqual(executables(oldDefault, "win32", { LOCALAPPDATA: root }), [oldDefault]);
  const calls = [];
  const content = await readQuota(candidates, undefined, synthetic(calls, (file) => {
    if (file === oldDefault) {
      throw exitError("INVALID_COMMAND", JSON.stringify({
        ok: false, changed: false,
        error: { code: "INVALID_COMMAND", message: "Check the command." },
      }));
    }
    return { stdout: JSON.stringify({ ok: true, accounts: [{ id: "go", status: "healthy" }] }) };
  }));
  assert.deepEqual(calls.map((call) => call.file), [oldDefault, "aqd.exe"]);
  assert.deepEqual(JSON.parse(content), [{ id: "go", status: "healthy" }]);
});

test("an explicitly configured absolute path is authoritative", () => {
  const configured = join(tmpdir(), "custom", "aqd.exe");
  assert.deepEqual(executables(configured, "win32", { LOCALAPPDATA: tmpdir() }), [configured]);
});

test("classification separates absent, unsupported and operational failures", () => {
  const missing = Object.assign(new Error("missing"), { code: "ENOENT" });
  assert.equal(classify(missing).kind, "absent");
  const unsupported = Object.assign(new Error("exit"), {
    code: 1,
    stdout: JSON.stringify({ ok: false, error: { code: "INVALID_COMMAND" } }),
  });
  assert.deepEqual(classify(unsupported), { kind: "unsupported", code: "INVALID_COMMAND" });
  assert.equal(classify(Object.assign(new Error("exit"), { code: 1, stdout: "not json" })).kind,
    "failed");
  assert.equal(classify(Object.assign(new Error("invalid"), { code: "ENOEXEC" })).kind, "invalid");
  assert.equal(classify(Object.assign(new Error("spawn"), { code: "UNKNOWN", syscall: "spawn" })).kind,
    "invalid");
  assert.equal(classify(Object.assign(new Error("denied"), { code: "EACCES" })).kind, "failed");
});

test("a broken default executable falls through and is not reported as missing", async () => {
  const calls = [];
  const recovered = await readQuota(["broken-aqd.exe", "aqd.exe"], undefined,
    synthetic(calls, (file) => {
      if (file === "broken-aqd.exe") {
        throw Object.assign(new Error("spawn"), { code: "UNKNOWN", syscall: "spawn" });
      }
      return { stdout: JSON.stringify({ ok: true, accounts: [] }) };
    }));
  assert.equal(calls.length, 2);
  assert.match(recovered, /^In QuotaMochi/);

  const invalid = await readQuota(["broken-aqd.exe"], undefined,
    synthetic([], () => {
      throw Object.assign(new Error("invalid"), { code: "ENOEXEC" });
    }));
  assert.match(invalid, /could not run the aqd executable/i);
  assert.doesNotMatch(invalid, /was not found/i);
});

test("operational failures are reported without masking them as missing", async () => {
  const calls = [];
  const content = await readQuota(["aqd.exe", "second-aqd"], undefined, synthetic(calls, () => {
    throw exitError("STORAGE_UNAVAILABLE", JSON.stringify({
      ok: false, error: { code: "STORAGE_UNAVAILABLE" },
    }));
  }));
  assert.equal(calls.length, 1);
  assert.match(content, /could not read saved quota/i);
  assert.doesNotMatch(content, /was not found/i);
  assert.match(content, /--provider opencode-go --auth local/);

  const malformed = await readQuota(["aqd.exe"], undefined,
    synthetic([], () => ({ stdout: "not json" })));
  assert.match(malformed, /could not read saved quota/i);
});

test("unsupported candidates are distinguished from an absent executable", async () => {
  const unsupported = await readQuota(["old-aqd"], undefined, synthetic([], () => ({
    stdout: JSON.stringify({ ok: false, error: { code: "INVALID_COMMAND" } }),
  })));
  assert.match(unsupported, /Use an aqd build with the quota list command/);
  assert.doesNotMatch(unsupported, /was not found/);

  const absent = await readQuota(["missing-aqd"], undefined, synthetic([], () => {
    throw Object.assign(new Error("missing"), { code: "ENOENT" });
  }));
  assert.match(absent, /was not found/);
});

test("an aborted request stops without trying later candidates", async () => {
  const controller = new AbortController();
  controller.abort(new Error("fixture abort"));
  const calls = [];
  await assert.rejects(
    readQuota(["first", "second"], controller.signal, synthetic(calls, () => {
      throw new Error("unreachable");
    })),
    /fixture abort/,
  );
  assert.equal(calls.length, 0);
});

test("reads an empty isolated Go account list with real aqd", {
  skip: !process.env.AQD_TEST_EXECUTABLE && "set AQD_TEST_EXECUTABLE to the dev aqd binary",
}, async (t) => {
  const root = await mkdtemp(join(tmpdir(), "quotamochi-opencode-"));
  const previous = process.env.AI_QUOTA_PROFILE_DIR;
  process.env.AI_QUOTA_PROFILE_DIR = root;
  t.after(async () => {
    if (previous === undefined) delete process.env.AI_QUOTA_PROFILE_DIR;
    else process.env.AI_QUOTA_PROFILE_DIR = previous;
    await rm(root, { recursive: true, force: true });
  });
  const { tool } = await load(process.env.AQD_TEST_EXECUTABLE);
  const result = await tool.execute({}, {});
  assert.match(result.content, /^In QuotaMochi/);
  assert.match(result.content, /second Go account/);
});
