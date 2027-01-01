'use strict';
// The official key has no private counterpart here. Establish a disposable
// authority in a throw-away copy BEFORE freezing the project and the CLI.
// Production tools have no override for the trust key or the feed address.
const assert=require('node:assert/strict');
const fs=require('node:fs');
const path=require('node:path');
const os=require('node:os');
const {generateKeyPairSync}=require('node:crypto');
const {spawnSync}=require('node:child_process');
const {sha,wire}=require('../vendor/quietshift-auto/common.cjs');
const {version,BUNDLED}=require('../vendor/quietshift-auto/bootstrap/format.cjs');
const tools=require('../vendor/quietshift-auto/tools/format.cjs');
const kit='vendor/quietshift-auto';
const scripts='scripts/quietshift-build.cjs';
const join=path.join;
const read=p=>fs.readFileSync(p);
const json=p=>JSON.parse(read(p));
const origin=path.resolve(__dirname,'..');
const marker='WINDECK_NATIVE_FUTURE_PROBE';
const future=[version(BUNDLED).major,version(BUNDLED).minor+1,0].join('.');
function createFixture() {
  const home=fs.mkdtempSync(join(fs.realpathSync.native(os.tmpdir()),'windeck-tools-'));
  const project=join(home,'src');
  fs.mkdirSync(project);
  const root=name=>join(project,name);
  for(const name of ['package.json','quietshift.auto.json','quietshift.project.json','quietshift.components.json',
    'quietshift.tools.json','scripts',kit]) fs.cpSync(join(origin,name),root(name),{recursive:true});
  const trust=kit+'/bootstrap/trust.json';
  const file='scripts/quietshift-bridge.lock.json';
  const lock=json(root(file));
  const {publicKey,privateKey}=generateKeyPairSync('ed25519');
  const source=join(home,'auto-v1.qsu');
  const feed=join(home,'tools-v1.qsu');
  assert.notEqual(publicKey.export({type:'spki',format:'pem'}),json(root(trust)).publicKey);
  fs.writeFileSync(root(trust),JSON.stringify({format:'quietshift/sdk-trust/1',source,
    publicKey:publicKey.export({type:'spki',format:'pem'})}));
  lock['bootstrap/trust.json']=sha(read(root(trust)));
  fs.writeFileSync(root(file),JSON.stringify(lock));
  const env={...process.env,HOME:home,USERPROFILE:home,LOCALAPPDATA:home,
    GIT_ALLOW_PROTOCOL:'file',GIT_CONFIG_NOSYSTEM:'1',GIT_CONFIG_GLOBAL:join(home,'empty')};
  for (const k of ['WINDECK_QS_BUILD','WINDECK_LOCAL_CONFIG','WINDECK_SIGNED_SEED','QUIETSHIFT_SIGNING_KEY',
    'GH_TOKEN','GITHUB_TOKEN','GIT_DIR','GIT_WORK_TREE','GIT_INDEX_FILE','NODE_OPTIONS']) delete env[k];
  function run(args,extra={},ok=true) {
    const result=spawnSync(process.execPath,args,{cwd:project,env:{...env,...extra},
      windowsHide:true,timeout:110000,encoding:'utf8'});
    if(result.error) throw result.error;
    if(!ok) { assert.notEqual(result.status,0,'Expected rejection'); return result.stderr; }
    assert.equal(result.status,0,result.stderr.slice(0,1600));
    return result.stdout.trim();
  }
  function offer(v=future, change=()=>{}) {
    const names=new Set([...Object.keys(lock).filter(k=>!k.startsWith('runtime/') &&
      !['bootstrap/trust.json','quietshift.auto.json','windeck-session.cjs'].includes(k)),...tools.required]);
    const files=new Map([...names].sort().map(n=>[n,read(root(kit+'/'+n))]));
    files.set('package.json',Buffer.from(JSON.stringify({...json(root(kit+'/package.json')),version:v})));
    const edit=(n,fn)=>files.set(n,Buffer.from(fn(files.get(n).toString())));
    edit('native/verification.rs',s=>s.replace('-> io::Result<Verified> {',
      '-> io::Result<Verified> {\n    std::hint::black_box("'+marker+'");'));
    assert.ok(files.get('native/verification.rs').includes(marker));
    edit('start.cjs',s=>s+'\n// WinDeck future bridge '+v+'\n');
    edit('sdk/quietshift-native/shared/blocks.cjs',s=>s.replace('if (end > MIN) {',
      'if (end > MIN) { end = MIN; } else if (false) {'));
    files.set('bootstrap/future-probe.cjs',Buffer.from('// Additional signed file\n'));
    edit('tools/worker.cjs',s=>s+'\nif(process.env.QUIETSHIFT_SIGNING_KEY||process.env.GH_TOKEN||process.env.GITHUB_TOKEN) process.exit(77);\n');
    change(files);
    const body=Buffer.from(JSON.stringify({format:tools.FORMAT,api:1,version:v,node:'24.5.0',
      files:[...files].map(([n,data])=>[n,data.toString('base64')])}));
    const raw=wire.encode(tools.ID,version(v).n,body,privateKey);
    fs.writeFileSync(feed,raw);
    return {files,raw};
  }
  function snapshot() {
    return Object.fromEntries(fs.readdirSync(project,{recursive:true}).sort().flatMap(n=>{
      if(n.split(path.sep).includes('target')) return [];
      return fs.lstatSync(root(n)).isFile()?[[n,sha(read(root(n)))]]:[];
    }));
  }
  return {home,root,project,env,feed,run,offer,snapshot,prepare:()=>JSON.parse(run([scripts,'prepare'])),
    audit:(extra,ok)=>run([scripts,'audit'],extra,ok)};
}
module.exports={createFixture,marker,future};
