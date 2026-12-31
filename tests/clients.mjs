import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { delimiter, join, relative, resolve, sep } from "node:path";

const binary = resolve(process.argv[2] ?? "target/debug/smithplates-http-typescript");
const fixture = (name) => readFileSync(`tests/fixtures/${name}.json`);
const expected = JSON.parse(fixture("expected"));

function hashes(root) {
  const result = {};
  for (const file of readdirSync(root, { recursive: true, withFileTypes: true })) {
    if (!file.isFile()) continue;
    const path = join(file.parentPath, file.name);
    const key = relative(root, path).split(sep).join("/");
    result[key] = createHash("sha256").update(readFileSync(path)).digest("hex");
  }
  return result;
}

function exercise(dir, transport, model, test) {
  const settings = JSON.parse(fixture(model === "grouped" ? "grouped-settings" : "settings"));
  settings.typescript.http.client.httpLibrary = transport;
  const config = join(dir, "settings.json");
  const output = join(dir, "output");
  writeFileSync(config, JSON.stringify(settings));
  const run = spawnSync(binary, ["--settings", config, "--output", output], {
    input: fixture(model),
    encoding: "utf8",
  });
  if (run.error) throw run.error;
  assert.equal(run.status, 0, run.stderr);
  assert.equal(run.stdout, "");
  assert.equal(run.stderr, "");
  assert.deepEqual(hashes(output), expected[`${transport}-${model}`]);

  copyFileSync("tests/tsconfig.json", join(output, "tsconfig.json"));
  copyFileSync(`tests/clients/${test}.test.ts`, join(output, "client.test.ts"));
  execFileSync(process.execPath, ["node_modules/typescript/bin/tsc", "-p", output], {
    stdio: "inherit",
  });
  const js = join(output, "js");
  const roots = [join(js, "src"), join(js, "models")];
  execFileSync(process.execPath, ["--test", join(js, "client.test.js")], {
    env: {
      ...process.env,
      NODE_PATH: roots.join(delimiter),
      NO_PROXY: "127.0.0.1",
      no_proxy: "127.0.0.1",
    },
    stdio: "inherit",
  });
}

mkdirSync("target", { recursive: true });
for (const [transport, model, test] of [
  ["fetch", "warehouse", "fetch"],
  ["axios", "warehouse", "axios"],
  ["fetch", "auth", "auth"],
  ["fetch", "chat", "chat"],
  ["axios", "chat", "chat"],
  ["fetch", "grouped", "grouped"],
  ["axios", "grouped", "grouped"],
]) {
  console.log(`${transport}: ${model}`);
  const dir = mkdtempSync(resolve("target/clients-"));
  try {
    exercise(dir, transport, model, test);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}
