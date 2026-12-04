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

function executables(configured) {
  if (typeof configured === "string" && isAbsolute(configured)) return [configured];
  const name = process.platform === "win32" ? "aqd.exe" : "aqd";
  if (process.platform === "win32") {
    const localData = process.env.LOCALAPPDATA ?? join(homedir(), "AppData", "Local");
    const installed = join(localData, "Programs", "QuotaMochi", name);
    return [installed, name];
  }
  return [name];
}

async function readQuota(candidates, signal) {
  for (const file of candidates) {
    try {
      const { stdout } = await run(file, ["quota", "list", "--provider", "opencode-go", "--json"], {
        signal, timeout: 5000, maxBuffer: 512 * 1024, windowsHide: true,
      });
      const result = JSON.parse(stdout);
      if (result.ok && Array.isArray(result.accounts)) {
        return result.accounts.length ? JSON.stringify(result.accounts, null, 2) : setup;
      }
    } catch (error) {
      if (signal?.aborted) throw error;
      if (error.code === "ENOENT") continue;
      return "Could not read saved quota. Use an aqd build with the quota list command.\n" + setup;
    }
  }
  return "QuotaMochi was not found. Set the plugin's aqdPath to the absolute path of aqd.\n" + setup;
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
