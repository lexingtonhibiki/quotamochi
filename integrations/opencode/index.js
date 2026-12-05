import { execFile } from "node:child_process";
import { homedir } from "node:os";
import { isAbsolute, join } from "node:path";
import { promisify } from "node:util";

const run = promisify(execFile);
const setup = [
  "In QuotaMochi, open Accounts & connections and choose Connect local accounts.",
  "Or run: aqd account add --provider opencode-go --auth local --json",
  "For a second Go account, use a unique --id and --auth env --key-env VARIABLE_NAME.",
  "Use the name of a variable set in the local environment. Never put the key in chat or arguments.",
].join("\n");

function executables(configured, platform = process.platform, env = process.env) {
  if (typeof configured === "string" && isAbsolute(configured)) return [configured];
  const name = platform === "win32" ? "aqd.exe" : "aqd";
  if (platform === "win32") {
    const localData = env.LOCALAPPDATA ?? join(homedir(), "AppData", "Local");
    const installed = join(localData, "Programs", "QuotaMochi", name);
    return [installed, name];
  }
  return [name];
}

const notFound = "QuotaMochi was not found. Set the plugin's aqdPath to the absolute path of aqd.\n" + setup;
const unsupported = "Could not read saved quota. Use an aqd build with the quota list command.\n" + setup;
const invalidExecutable = "QuotaMochi could not run the aqd executable. Reinstall QuotaMochi or set a valid absolute aqdPath.\n" + setup;
const unreadable = "QuotaMochi could not read saved quota. Check that aqd can open the local profile.\n" + setup;

function failure(output) {
  try {
    const result = JSON.parse(output);
    if (result?.ok === false) return result.error?.code;
  } catch {
    // Not a JSON diagnostic; treated as an operational failure below.
  }
  return undefined;
}

// An absent candidate is skippable. A candidate that starts but cannot serve
// this command (for example an older build, INVALID_COMMAND) is also skippable
// so automatic discovery can try the next candidate. Operational failures from
// a working executable are reported instead of silently falling through.
function classify(error, stdout) {
  if (["ENOENT", "ENOTDIR"].includes(error.code)) return { kind: "absent" };
  if (["ENOEXEC", "EINVAL"].includes(error.code) ||
      (error.code === "UNKNOWN" && error.syscall === "spawn")) {
    return { kind: "invalid" };
  }
  const code = failure(stdout) ?? failure(error.stdout);
  if (code === "INVALID_COMMAND" || code === "UNSUPPORTED_COMMAND" ||
      code === "UNKNOWN_COMMAND" || code === "INVALID_PROVIDER") {
    return { kind: "unsupported", code };
  }
  return { kind: "failed", code };
}

function unsupportedResult(result) {
  return result?.ok === false && ["INVALID_COMMAND", "UNSUPPORTED_COMMAND",
    "UNKNOWN_COMMAND", "INVALID_PROVIDER"].includes(result.error?.code);
}

async function readQuota(candidates, signal, runner = run) {
  let sawUnsupported = false;
  let sawInvalid = false;
  for (const file of candidates) {
    if (signal?.aborted) throw signal.reason ?? new Error("aborted");
    let stdout;
    try {
      ({ stdout } = await runner(file, ["quota", "list", "--provider", "opencode-go", "--json"], {
        signal, timeout: 5000, maxBuffer: 512 * 1024, windowsHide: true,
      }));
    } catch (error) {
      if (signal?.aborted) throw error;
      const status = classify(error, error.stdout);
      if (status.kind === "absent") continue;
      if (status.kind === "invalid") {
        sawInvalid = true;
        continue;
      }
      if (status.kind === "unsupported") {
        sawUnsupported = true;
        continue;
      }
      return unreadable;
    }
    let result;
    try {
      result = JSON.parse(stdout);
    } catch {
      return unreadable;
    }
    if (result?.ok === true && Array.isArray(result.accounts)) {
      return result.accounts.length ? JSON.stringify(result.accounts, null, 2) : setup;
    }
    if (unsupportedResult(result)) {
      sawUnsupported = true;
      continue;
    }
    return unreadable;
  }
  if (sawUnsupported) return unsupported;
  return sawInvalid ? invalidExecutable : notFound;
}

export default {
  id: "quotamochi",
  async setup(ctx) {
    const candidates = executables(ctx.options.aqdPath);
    await ctx.tool.transform((editor) => {
      editor.add({
        name: "quotamochi_opencode_go",
        description: "Read saved OpenCode Go quota from QuotaMochi or get local setup instructions. Use only when requested.",
        input: { type: "object", properties: {}, additionalProperties: false },
        options: { codemode: false },
        execute: async (_input, context) => ({ content: await readQuota(candidates, context.signal) }),
      });
    });
    await ctx.command.transform((editor) => {
      editor.add({
        name: "quotamochi",
        description: "Check OpenCode Go quota or get connection steps",
        async execute({ sessionID, prompt, delivery }) {
          await ctx.session.prompt({
            ...prompt,
            sessionID,
            delivery,
            text: "Use the quotamochi_opencode_go tool and summarize its result. Show separate accounts, observed times and reset times when available, and label stale data. If no account is connected, show the setup steps. Do not change settings or ask for a secret.",
          });
        },
      });
    });
  },
};

export { classify, executables, readQuota };
