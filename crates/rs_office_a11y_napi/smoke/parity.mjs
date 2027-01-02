// The Node binding against the same recorded answers the browser module and
// the native tests are held to: one engine, three ways in, one result.
//
//   node crates/rs_office_a11y_napi/smoke/parity.mjs [path to the .node]
import { createRequire } from 'node:module';
import { readFileSync } from 'node:fs';
import { isDeepStrictEqual } from 'node:util';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const addon = resolve(process.argv[2] ?? resolve(here, '../../../target/a11y-napi/rs_office_a11y.node'));
const engine = createRequire(import.meta.url)(addon);
const { cases } = JSON.parse(readFileSync(resolve(here, '../../rs_office_a11y/tests/data/host_parity.json'), 'utf8'));
const info = JSON.parse(engine.engineInfo());
const different = [];
let findings = 0;
const started = performance.now();
await Promise.all(cases.map(async (c) => {
    const got = JSON.parse(await engine.checkHost(JSON.stringify(c.doc), JSON.stringify(c.capabilities), c.level));
    findings += got.findings.length;
    if (!isDeepStrictEqual(got, c.expected)) different.push(c.name);
}));
console.log(`${info.binding} ${info.engineVersion} (${String(info.sourceCommit).slice(0, 12)}${info.sourceDirty ? ', uncommitted changes' : ''}): ${cases.length} documents, ${findings} findings, ${(performance.now() - started).toFixed(0)} ms`);
if (different.length) {
    console.error(`${different.length} differ:\n  ${different.slice(0, 20).join('\n  ')}`);
    process.exit(1);
}
console.log('The Node binding agrees with the recorded answers on every value.');
