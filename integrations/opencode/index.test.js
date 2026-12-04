import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import plugin from "./index.js";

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
