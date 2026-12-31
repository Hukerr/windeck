'use strict';
// Exercise the real Auto publisher on two WinDeck binaries. This test never
// reads release credentials, constructs events or contacts a GitHub remote.
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const {execFileSync} = require('node:child_process');
const assert = require('node:assert/strict');
const {generateKeyPairSync} = require('node:crypto');
const {deliverVerified} = require('../vendor/quietshift-auto/github.cjs');
const {verified, serial, sha, BRANCH} = require('../vendor/quietshift-auto/common.cjs');

const [tagA, fileA, tagB, fileB, worker, setup] = process.argv.slice(2);
assert.equal(process.platform, 'win32');
assert.ok(serial(tagB) > serial(tagA));
assert.ok(!process.env.QUIETSHIFT_SIGNING_KEY, 'Run outside a signing environment');
assert.ok(!process.env.GIT_DIR && !process.env.GIT_WORK_TREE);
const root = fs.mkdtempSync(path.join(os.tmpdir(), 'windeck-git-test-'));
try {
  // Restrict all child Git processes to local file transport.
  process.env.GIT_ALLOW_PROTOCOL = 'file';
  process.env.GIT_CONFIG_GLOBAL = 'NUL';
  process.env.GIT_CONFIG_NOSYSTEM = '1';
  const client = path.join(root, 'client');
  const remote = path.join(root, 'feed.git');
  const git = (...args) => execFileSync('git',args,{cwd:root,maxBuffer:2<<20});
  git('init','--bare','-q',remote);
  git('init','-q',client);
  git('-C',client,'remote','add','origin',remote);
  const pair = generateKeyPairSync('ed25519');
  const id = 'local.windeck.acceptance';
  const doc = {...require('../quietshift.project.json'),id};
  const cfg = {...require('../quietshift.auto.json'),id,repository:'local/test-feed',url:'https://raw.githubusercontent.com/local/test-feed/'+BRANCH+'/latest.qsu',
    publicKey:pair.publicKey.export({format:'pem',type:'spki'})};
  const payload = path.join(root,'payload');
  const project = path.join(root,'project');
  fs.mkdirSync(payload);
  fs.mkdirSync(project);
  for (const [name,value] of Object.entries({project:doc,auto:cfg})) {
    for(const folder of [payload, project]) fs.writeFileSync(path.join(folder,'quietshift.'+name+'.json'),JSON.stringify(value));
  }
  const publish = (file,tag) => {
    fs.copyFileSync(file, path.join(payload,'windeck.exe'));
    process.env.QUIETSHIFT_SIGNING_KEY = pair.privateKey.export({format:'pem',type:'pkcs8'});
    try { return deliverVerified(client,tag,payload,project).status; }
    finally { delete process.env.QUIETSHIFT_SIGNING_KEY; }
  };
  assert.equal(publish(fileA,tagA),'published');
  assert.equal(publish(fileB,tagB),'published');
  assert.equal(publish(fileB,tagB),'unchanged');
  assert.equal(publish(fileA,tagA),'older');
  assert.throws(()=>publish(fileA,tagB), /同一个标签/);
  assert.equal(git('-C',remote,'rev-list','--count',BRANCH).toString().trim(),'2');
  const read = name => git('-C',remote,'show',BRANCH+':'+name);
  const latest = verified(read('latest.qsu'),cfg);
  assert.equal(latest.version,serial(tagB));
  const {blocks,sha256} = JSON.parse(latest.body).entries[0][1];
  const host = Buffer.concat(blocks.map(([size,hash])=>{
    const data = read('blocks/'+hash+'.qsb');
    assert.equal(sha(data),hash);
    assert.equal(data.length,size);
    return data;
  }));
  assert.equal(sha(host),sha256);
  assert.ok(host.equals(fs.readFileSync(fileB)));
  console.log('Verified',tagA,'->',tagB,'and replay, late delivery, conflict, reconstruction',sha256);
  if (worker && setup) {
    const {decode}=require('../vendor/quietshift-auto/components/manifest.cjs');
    const spec=structuredClone(require('../quietshift.components.json'));
    const tag=spec.legacyBridge.tag;
    // This replay always starts with the original migration release.
    spec.components[0].requires.worker=tag;
    spec.components[1].version=tag;
    const next=tag.replace(/\d+$/,n=>String(Number(n)+1));
    assert.ok(serial(tag)>serial(tagB));
    const configFile=path.join(payload,'quietshift.components.json');
    fs.writeFileSync(configFile,JSON.stringify(spec));
    assert.throws(()=>publish(fileB,tag),/不一致/);
    fs.copyFileSync(configFile,path.join(project,'quietshift.components.json'));
    fs.copyFileSync(fileB,path.join(payload,spec.legacyBridge.file));
    fs.mkdirSync(path.join(payload,'admin'));
    fs.copyFileSync(worker,path.join(payload,'admin/worker.exe'));
    fs.copyFileSync(setup,path.join(payload,'setup.exe'));
    assert.equal(publish(fileA,tag),'published');
    const frozen=read('latest.qsu');
    const x=verified(frozen,cfg);
    assert.equal(x.tag,tag);
    assert.equal(JSON.parse(x.body).entries[0][1].sha256,sha(fs.readFileSync(fileB)));
    const first=decode(read('components.qsu'),cfg);
    assert.equal(first.tag,tag);
    assert.equal(first.image.entries[0][1].sha256,sha(fs.readFileSync(fileA)));
    fs.unlinkSync(path.join(payload,spec.legacyBridge.file));
    assert.equal(publish(fileB,next),'published');
    assert.equal(publish(fileB,next),'unchanged');
    assert.throws(()=>publish(fileA,next),/复用版本/);
    assert.deepEqual(frozen,read('latest.qsu'));
    const second=decode(read('components.qsu'),cfg);
    assert.equal(second.tag,next);
    assert.equal(second.system.digest,first.system.digest);
    for(const [name,s] of second.image.entries) {
      const content=Buffer.concat(s.blocks.map(([size,h])=>{
        const bytes=read('blocks/'+h+'.qsb');
        assert.equal(bytes.length,size);
        assert.equal(sha(bytes),h);
        return bytes;
      }));
      assert.equal(sha(content),s.sha256);
      if(name!=='windeck.exe') assert.deepEqual(content,fs.readFileSync(path.join(payload,name)));
    }
    assert.equal(git('-C',remote,'rev-list','--count',BRANCH).toString().trim(),'4');
    console.log('Local dual delivery, preserved bridge, complete signed sets and conflict protection OK');
  }
} finally {
  fs.rmSync(root,{recursive:true,force:true,maxRetries:5});
}
