#!/usr/bin/env node
// Run inside a Sampan agent terminal. No packages or configuration files.
const usage = `Usage: node sampan-agent.mjs open <project-path> [line [column]]
       node sampan-agent.mjs progress <message> [step total]
       node sampan-agent.mjs context`;

function count(value, min) {
  if (!/^\d+$/.test(value) || Number(value) < min || Number(value) > 0xffffffff) throw new Error(usage);
  return Number(value);
}

function argumentsFor(command, args) {
  const [first, second, third] = args;
  if (command === "open" && first && args.length <= 3) {
    return { path: first, line: count(second ?? "1", 1), column: count(third ?? "1", 1) };
  }
  if (command === "progress" && first) {
    if (args.length === 1) return { message: first };
    if (args.length === 3) return { message: first, step: count(second, 0), total: count(third, 1) };
  }
  if (command === "context" && args.length === 0) return {};
  throw new Error(usage);
}

async function main(command, ...args) {
  if (!command || command === "--help" || command === "-h") return console.log(usage);
  const body = argumentsFor(command, args);
  const { SAMPAN_AGENT_URL: base, SAMPAN_AGENT_TOKEN: token } = process.env;
  if (!/^http:\/\/127\.0\.0\.1:[1-9]\d{0,4}$/.test(base) || !/^[0-9a-f]{64}$/.test(token)) {
    throw new Error("Start an Agent Terminal from Change Tracker in Sampan first.");
  }
  const response = await fetch(base + "/" + command, {
    method: "POST",
    headers: { "Content-Type": "application/json", Authorization: "Bearer " + token },
    body: JSON.stringify(body),
    redirect: "error",
    signal: AbortSignal.timeout(5000),
  }).catch(() => { throw new Error("Sampan is unavailable. Check that tracking is still running."); });
  if (response.status === 403) throw new Error("Sampan rejected this session.");
  if (!response.ok) throw new Error("Sampan rejected the request (" + response.status + "). Check the path and arguments.");
  // No credentials, absolute paths or source text in script output.
  if (command === "context") console.log(JSON.stringify(await response.json()));
}

main(...process.argv.slice(2)).catch((error) => {
  console.error(error.message);
  process.exitCode = 1;
});
