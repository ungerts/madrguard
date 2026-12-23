// Smoke test and usage example for the Node.js build of madrguard-wasm.
//
//   wasm-pack build crates/madrguard-wasm --target nodejs --out-dir ../../target/wasm-pkg/nodejs
//   node crates/madrguard-wasm/examples/node/check.cjs [--sarif out.sarif] [--gitlab out.json] [file.md ...]
//
// Without files, a built-in sample is checked. `--sarif` also writes the
// result as a SARIF 2.1.0 log, `--gitlab` as a GitLab Code Quality report. Set MADRGUARD_WASM_PKG to
// load the package from another directory. Exits with 1 when diagnostics
// reach the configured `fail_on` severity, like the CLI.

"use strict";

const fs = require("node:fs");
const path = require("node:path");

const pkg =
  process.env.MADRGUARD_WASM_PKG ??
  path.join(__dirname, "..", "..", "..", "..", "target", "wasm-pkg", "nodejs");
const madrguard = require(path.resolve(pkg, "madrguard_wasm.js"));

const SAMPLE = `# Use PostgreSQL

## Context and Problem Statement

Which database should we use?
`;

const args = process.argv.slice(2);
function fileOption(name) {
  const at = args.indexOf(name);
  if (at < 0) return undefined;
  const file = args[at + 1];
  if (!file) {
    console.error(`${name} needs a file name`);
    process.exit(2);
  }
  args.splice(at, 2);
  return file;
}
const sarifFile = fileOption("--sarif");
const gitlabFile = fileOption("--gitlab");

const targets = args.map((file) => ({
  // Paths are project-relative with "/" separators.
  path: path.relative(process.cwd(), file).split(path.sep).join("/"),
  text: fs.readFileSync(file, "utf8"),
}));
if (targets.length === 0) {
  targets.push({ path: "docs/decisions/0001-use-postgresql.md", text: SAMPLE });
}

// Step 1: ask what the engine needs to know about the project.
const input = { targets, today: new Date().toISOString().slice(0, 10) };
const needed = madrguard.requirements(input);

// Step 2: answer from the file system. Directory listings and external URLs
// are left unanswered here; those checks are reported as skipped.
input.files = [];
input.missing = [];
for (const p of needed.paths) {
  (fs.existsSync(p) ? input.files : input.missing).push(p);
}
input.supporting = needed.documents
  .filter((p) => fs.existsSync(p))
  .map((p) => ({ path: p, text: fs.readFileSync(p, "utf8") }));

const report = madrguard.checkWorkspace(input);
if (sarifFile) {
  // The same report as SARIF; artifact URIs are relative to %SRCROOT%.
  const log = madrguard.checkWorkspaceSarif(input);
  fs.writeFileSync(sarifFile, JSON.stringify(log, null, 2) + "\n");
}
if (gitlabFile) {
  // Run from the repository root: GitLab needs repository-relative paths.
  const issues = madrguard.checkWorkspaceGitlab(input);
  fs.writeFileSync(gitlabFile, JSON.stringify(issues, null, 2) + "\n");
}

console.log(`madrguard ${madrguard.version()} (WebAssembly)`);
for (const d of report.diagnostics) {
  const { path: file, start } = d.location;
  const at = start ? `${file}:${start.line}:${start.column}` : file;
  console.log(`${at}: ${d.severity} ${d.rule_id} ${d.message}`);
}
const s = report.summary;
console.log(
  `${report.documents_checked} document(s): ${s.errors} error(s), ${s.warnings} warning(s), ` +
    `${s.infos} info(s), ${s.skipped} skipped check(s)`,
);

const rank = { info: 0, warning: 1, error: 2 };
const failing = report.diagnostics.filter((d) => rank[d.severity] >= rank[s.fail_on]);
process.exitCode = failing.length > 0 || report.failures.length > 0 ? 1 : 0;
