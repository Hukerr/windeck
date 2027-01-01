'use strict';
// Used only on disposable copies of the bridge. All signing keys are ephemeral.
const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');
const {generateKeyPairSync} = require('node:crypto');
const {wire} = require('../vendor/quietshift-auto/common.cjs');
const format = require('../vendor/quietshift-auto/bootstrap/format.cjs');
const lock = require('../scripts/quietshift-bridge.lock.json');

function fixture(lab) {
  const dest = path.join(lab, 'qs-bridge');
  const config = JSON.parse(fs.readFileSync(path.join(lab, 'quietshift.auto.json')));
  assert.equal(config.id, 'local.windeck.acceptance');
  assert.equal(config.url, 'https://example.invalid/latest.qsu');
  assert.notEqual(config.publicKey, require('../quietshift.auto.json').publicKey);
  const keys = generateKeyPairSync('ed25519');
  const source = path.join(lab, 'auto-v1.qsu');
  const trust = JSON.stringify({format:'quietshift/sdk-trust/1',source,
    publicKey:keys.publicKey.export({type:'spki',format:'pem'})});
  fs.writeFileSync(path.join(lab, 'sdk-test-trust.json'), trust, {flag:'wx'});
  fs.writeFileSync(path.join(dest, 'bootstrap/trust.json'), trust);
  fs.copyFileSync(path.join(lab, 'quietshift.auto.json'), path.join(dest, 'quietshift.auto.json'));

  function publish(version, {badSignature, unhealthy, wrongOffer, wrongComponent, node='24.5.0', api=1}={}) {
    const files = [];
    for (const name of Object.keys(lock)) {
      if (name.startsWith('components/') || name.startsWith('runtime/') || name.startsWith('bootstrap/') || ['quietshift.auto.json','start.cjs','windeck-session.cjs'].includes(name)) continue;
      // The older, immutable .15 supervisor must be able to receive the new
      // SDK without gaining any new files in its installed bridge.
      let bytes = fs.readFileSync(path.join(__dirname, '../vendor/quietshift-auto',name));
      if (name === 'package.json') bytes = Buffer.from(JSON.stringify({...JSON.parse(bytes),version}));
      if (unhealthy && name === 'runtime.cjs') bytes = Buffer.concat([bytes, Buffer.from('\nmodule.exports.health=async()=>false;\n')]);
      if (wrongOffer && name === 'native.cjs') bytes = Buffer.concat([bytes, Buffer.from('\nmodule.exports.inspect=async()=>({entry:"wrong.exe"});\n')]);
      if (wrongComponent && name === 'sdk/auto/components.cjs') bytes = Buffer.concat([bytes, Buffer.from(`
const original=module.exports;
module.exports=Object.freeze({...original,review:(...args)=>{
  const reply=original.review(...args);
  return reply.id==='local.windeck.acceptance'?{...reply,digest:'wrong'}:reply;
}});
`)]);
      files.push([name,bytes.toString('base64')]);
    }
    const body = Buffer.from(JSON.stringify({format:format.FORMAT,api,version,node,files}));
    const signed = wire.encode(format.ID,format.version(version).n,body,keys.privateKey);
    if (badSignature) signed[0] ^= 1;
    fs.writeFileSync(source+'.new',signed,{flag:'wx'});
    fs.renameSync(source+'.new',source);
  }
  return {publish,source};
}
module.exports = {fixture};
