// Node smoke test of the rs_office_a11y Node-API addon.
//
//   cargo build -p rs_office_a11y_napi --release
//   cargo run -p rs_office_a11y_napi --example make_fixture -- target/a11y-napi/fixture.docx
//   node crates/rs_office_a11y_napi/smoke/smoke.mjs target/a11y-napi/fixture.docx
//
// The first argument is the document make_fixture wrote. The optional second
// is a built addon to load; without it the library in target/release is
// copied to target/a11y-napi/rs_office_a11y.node and that copy is loaded
// (CARGO_TARGET_DIR is honoured). Exits 1 when any check fails.
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, '..', '..', '..');
const ALT_RULE = 'docx.object.alt-text';

const [fixturePath, addonArgument] = process.argv.slice(2);
if (!fixturePath) {
  console.error('usage: node smoke.mjs <fixture.docx> [addon.node]');
  process.exit(2);
}

function addonPath() {
  if (addonArgument) return path.resolve(addonArgument);
  const library = {
    darwin: 'librs_office_a11y_napi.dylib',
    linux: 'librs_office_a11y_napi.so',
    win32: 'rs_office_a11y_napi.dll',
  }[process.platform];
  if (!library) throw new Error(`no addon is built for ${process.platform}`);
  const target = process.env.CARGO_TARGET_DIR
    ? path.resolve(process.env.CARGO_TARGET_DIR)
    : path.join(root, 'target');
  const out = path.join(target, 'a11y-napi');
  fs.mkdirSync(out, { recursive: true });
  const node = path.join(out, 'rs_office_a11y.node');
  fs.copyFileSync(path.join(target, 'release', library), node);
  return node;
}

let failed = 0;
let passed = 0;
function check(name, ok, detail) {
  if (ok) passed += 1;
  else failed += 1;
  const shown =
    detail === undefined
      ? ''
      : ' — ' + (typeof detail === 'string' ? detail : JSON.stringify(detail)).slice(0, 300);
  console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${shown}`);
}
async function rejects(name, code, call) {
  try {
    await call();
    check(name, false, 'resolved');
  } catch (e) {
    check(name, String(e.message).startsWith(`${code}: `), e.message);
  }
}
const altFindings = (report) =>
  report.findings
    .filter((f) => f.ruleId === ALT_RULE)
    .map((f) => ({ target: f.target, outcome: f.outcome }));

async function main() {
  const file = addonPath();
  const engine = require(file);
  const fixture = fs.readFileSync(fixturePath);

  // engineInfo
  const info = JSON.parse(engine.engineInfo());
  check('engineInfo names the binding', info.binding === 'napi', {
    engineVersion: info.engineVersion,
    sourceCommit: info.sourceCommit,
    sourceDirty: info.sourceDirty,
  });
  check(
    'engineInfo reports the native limits',
    info.limits.maxInputBytes === 512 * 1024 * 1024 && info.limits.maxDocuments === 16,
    info.limits,
  );
  check('engineInfo lists the host rules', Array.isArray(info.hostRules) && info.hostRules.length > 0, info.hostRules.length);

  // openDocument
  const handle = await engine.openDocument(fixture, 'smoke');
  check('openDocument resolves with a handle', Number.isInteger(handle) && handle > 0, handle);
  const state = JSON.parse(await engine.stateJson(handle));
  check('stateJson is the document at revision 0', state.documentId === 'smoke' && state.format === 'docx' && state.revision === 0, {
    format: state.format,
    revision: state.revision,
  });
  const snapshot = JSON.parse(await engine.snapshotJson(handle));
  check('snapshotJson has nodes', Array.isArray(snapshot.nodes) && snapshot.nodes.length >= 3, snapshot.nodes.length);
  check('writeBlock is null for a plain document', (await engine.writeBlock(handle)) === null);
  const parts = JSON.parse(await engine.partsJson(handle));
  check('partsJson lists the five entries', parts.length === 5, parts.map((p) => p.name));
  const partText = JSON.parse(await engine.partText(handle, 'word/document.xml', 64));
  check('partText cuts at maxBytes', partText.text.length === 64 && partText.truncated === true);
  check('partText is null for a picture', (await engine.partText(handle, 'word/media/image1.png', 64)) === null);
  const proposals = JSON.parse(await engine.proposalsJson(handle));
  check('proposalsJson is an object', proposals !== null && typeof proposals === 'object');

  // checkJson: both pictures fail the alternative text rule.
  const before = altFindings(JSON.parse(await engine.checkJson(handle)));
  check(
    'checkJson fails both pictures for alternative text',
    before.length === 2 && before.every((f) => f.outcome === 'fail') && before[0].target !== before[1].target,
    before,
  );
  if (before.length !== 2) throw new Error('the fixture does not have the two pictures the rest needs');
  const [first, second] = before.map((f) => f.target);

  // A change set for the second picture only.
  const operations = [
    {
      operationId: 'smoke-1',
      kind: 'set_alt_text',
      targetId: second,
      value: { description: 'A bar chart of revenue by quarter' },
    },
  ];
  const changeSet = await engine.changeSet(handle, JSON.stringify(operations));
  const result = JSON.parse(await engine.apply(handle, changeSet));
  check('apply commits', result.committed === true && result.revision === 1, {
    committed: result.committed,
    revision: result.revision,
  });
  check(
    'apply verifies the operation by reading it back',
    result.operations.length === 1 && result.operations[0].status === 'applied' && result.operations[0].verified === true,
    result.operations[0],
  );
  check('apply changed one part', result.changedParts.length === 1 && result.changedParts[0] === 'word/document.xml', result.changedParts);

  // bytes → reopen → check
  const saved = await engine.bytes(handle);
  check('bytes resolves with a Buffer that differs from the input', Buffer.isBuffer(saved) && saved.length > 0 && !saved.equals(fixture), saved.length);
  const reopened = await engine.openDocument(saved);
  const after = altFindings(JSON.parse(await engine.checkJson(reopened)));
  const outcome = (target) => after.find((f) => f.target === target)?.outcome;
  check('reopened: the first picture still fails', outcome(first) === 'fail', after);
  check('reopened: the second picture passes', outcome(second) === 'pass', after);

  // diffJson
  const diff = JSON.parse(await engine.diffJson(handle));
  check(
    'diffJson shows exactly one changed part',
    diff.length === 1 && diff[0].name === 'word/document.xml' && diff[0].status === 'changed',
    diff.map((d) => ({ name: d.name, status: d.status, after: d.after })),
  );

  // undo / redo
  const undone = JSON.parse(await engine.undo(handle));
  check('undo commits', undone.committed === true);
  check('undo returns the bytes that were opened', (await engine.bytes(handle)).equals(fixture));
  const redone = JSON.parse(await engine.redo(handle));
  check('redo commits', redone.committed === true);

  // relocate
  const secondNode = snapshot.nodes.find((n) => n.id === second);
  if (secondNode?.source) {
    const relocation = JSON.parse(await engine.relocate(reopened, JSON.stringify(secondNode.source)));
    check('relocate answers with a status', typeof relocation.status === 'string', relocation.status);
  } else {
    check('relocate answers with a status', false, 'the snapshot node has no source reference');
  }

  // checkHost
  const doc = {
    schema: info.hostSchema,
    host: 'word',
    kind: 'document',
    fileName: 'smoke.docx',
    properties: { title: { state: 'missing' }, language: { state: 'missing' } },
    nodes: [],
  };
  const hostResult = JSON.parse(await engine.checkHost(JSON.stringify(doc), JSON.stringify({ write: {} }), 'AA'));
  check(
    'checkHost returns findings',
    hostResult.level === 'AA' && Array.isArray(hostResult.findings) && hostResult.findings.length > 0,
    hostResult.findings.map((f) => f.ruleId ?? f.rule ?? f.id),
  );

  // Failures reject with `CODE: message`.
  await rejects('checkHost rejects an unknown level', 'INVALID_ARGUMENT', () => engine.checkHost(JSON.stringify(doc), '{"write":{}}', 'A'));
  await rejects('checkHost rejects another schema', 'SCHEMA_MISMATCH', () =>
    engine.checkHost(JSON.stringify({ ...doc, schema: 999 }), '{"write":{}}', 'AA'),
  );
  await rejects('openDocument rejects bytes that are no package', 'INVALID_PACKAGE', () => engine.openDocument(Buffer.from('not a zip')));
  await rejects('apply rejects a stale change set', 'REVISION_STALE', async () => {
    const stale = JSON.parse(changeSet);
    return engine.apply(handle, JSON.stringify({ ...stale, baseRevision: 0 }));
  });
  await rejects('apply rejects text that is not a change set', 'INVALID_ARGUMENT', () => engine.apply(handle, '{'));

  // The registry is bounded and says so.
  const extra = [];
  let full = null;
  for (let i = 0; i < 20 && full === null; i += 1) {
    try {
      extra.push(await engine.openDocument(fixture));
    } catch (e) {
      full = e.message;
    }
  }
  check('the 17th open document is refused, not evicted', extra.length === 14 && String(full).startsWith('LIMIT_EXCEEDED: '), { opened: extra.length + 2, full });
  check('the first handle is still open after the refusal', JSON.parse(await engine.stateJson(handle)).documentId === 'smoke');
  for (const h of extra) engine.closeDocument(h);

  // closeDocument
  check('closeDocument closes', engine.closeDocument(handle) === true && engine.closeDocument(reopened) === true);
  check('closeDocument is false for a closed handle', engine.closeDocument(handle) === false);
  await rejects('a closed handle is refused', 'INVALID_ARGUMENT', () => engine.checkJson(handle));

  console.log(`\n${passed} passed, ${failed} failed — ${path.relative(root, file)} (${fs.statSync(file).size} bytes), engine ${info.engineVersion}, commit ${String(info.sourceCommit).slice(0, 12)}${info.sourceDirty ? ' (dirty)' : ''}`);
}

main()
  .catch((e) => {
    failed += 1;
    console.error(`FAIL the smoke test stopped: ${e?.stack ?? e}`);
  })
  .finally(() => {
    process.exit(failed === 0 ? 0 : 1);
  });
