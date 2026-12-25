import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readyAction } from '../src/lib/update-action.ts';

const ready = { phase: 'ready', sha256Verified: true, access: 'direct', canApply: true };

test('only a verified download in a confirmed direct session can trigger installation', () => {
  assert.equal(readyAction(ready), 'install');
  assert.equal(readyAction({ ...ready, canApply: false }), 'manual');
  assert.equal(readyAction({ ...ready, access: undefined }), 'manual');
  for (const access of ['manual', 'policy', 'readOnly', 'launchFailed', 'futureState']) {
    for (const canApply of [true, false]) {
      assert.equal(readyAction({ ...ready, access, canApply }), 'manual');
    }
  }
});

test('the elevated session offers a user-initiated switch without scheduling installation', () => {
  const elevated = { ...ready, access: 'switchToStandard', canApply: false };
  assert.equal(readyAction(elevated), 'switch');
  assert.equal(readyAction({ ...elevated, access: 'manual' }), 'manual');
  assert.equal(readyAction(null), 'none');
  for (const status of [elevated, ready, { ...ready, access: 'manual' }]) {
    assert.equal(readyAction({ ...status, sha256Verified: false }), 'none');
    for (const phase of ['idle', 'fetching_checksum', 'downloading', 'verifying', 'failed', 'cancelled']) {
      assert.equal(readyAction({ ...status, phase }), 'none');
    }
  }
});
