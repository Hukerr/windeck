import { test } from 'node:test';
import assert from 'node:assert/strict';
import { withDefenderResult } from '../src/lib/defender-verdict.ts';

const report = { verdict: 'unknown', findings: [] };
const clean = { status: 'clean', message: 'clean' };
const threat = { status: 'threat', message: 'detection' };

test('an inconclusive rescan must replace a stale green result', () => {
  const first = withDefenderResult(report, clean);
  assert.equal(first.verdict, 'safe');
  for (const status of ['error', 'skipped', 'unrecognized']) {
    const scan = { status, message: 'inconclusive' };
    const retry = withDefenderResult(first, scan);
    assert.equal(retry.verdict, 'warn');
    assert.equal(retry.verdictSummary, scan.message);
    assert.equal(retry.findings.length, 1);
    assert.equal(retry.findings[0].severity, 'warn');
    assert.equal(withDefenderResult(retry, clean).verdict, 'safe');
  }
});

test('a later scan never erases a known threat or a warning from a different source', () => {
  const hit = withDefenderResult(report, threat);
  for (const scan of [clean, { status: 'error', message: 'missing' }, threat]) {
    const retry = withDefenderResult(hit, scan);
    assert.equal(retry.verdict, 'danger');
    assert.equal(retry.findings.filter((item) => item.severity === 'danger').length, 1);
    assert.equal(retry.verdictSummary, threat.message);
  }
  const warning = { verdict: 'warn', findings: [{ source: 'local', severity: 'warn', title: 'mismatch' }] };
  assert.equal(withDefenderResult(warning, clean).verdict, 'warn');
  const failed = withDefenderResult(warning, { status: 'error', message: 'interrupted' });
  const retry = withDefenderResult(failed, clean);
  assert.equal(retry.verdict, 'warn');
  assert.equal(retry.verdictSummary, 'mismatch');
});
