'use strict';
// Resolve exactly once before Tauri builds a release. The generated directory
// is an untrusted transport, not an authority. Recreate the expected file set
// from the pinned kit or a confirmed, reverified official tools archive.
const fs=require('node:fs');
const path=require('node:path');
const assert=require('node:assert/strict');
const {execFileSync}=require('node:child_process');
const {settings,sha}=require('../vendor/quietshift-auto/common.cjs');
const {BUNDLED,version}=require('../vendor/quietshift-auto/bootstrap/format.cjs');
const {forAudit}=require('../vendor/quietshift-auto/bootstrap/store.cjs');
const {options,mayInstall}=require('../vendor/quietshift-auto/tools/format.cjs');
const {setting}=require('../vendor/quietshift-auto/tools/index.cjs');
const {verifiedPlan}=require('../vendor/quietshift-auto/tools/execute.cjs');
const baseline=require('./quietshift-bridge.lock.json');
const root=path.resolve(__dirname,'..');
const target=path.join(root,'src-tauri/target');
const prepared=path.join(target,'qs-prepared');
const vendor=path.join(root,'vendor/quietshift-auto');
const app=settings(root);
const local='windeck-session.cjs';
const trust='bootstrap/trust.json';
const auto='quietshift.auto.json';
const sorted=obj=>Object.fromEntries(Object.entries(obj).sort(([a],[b])=>a<b?-1:a>b?1:0));
const marker=id=>'windeck/qs-build/1:'+id;
const bytes=name=>fs.readFileSync(name);
function directory(dir) {
  assert.ok(fs.lstatSync(dir).isDirectory() && !path.relative(dir,fs.realpathSync.native(dir)), 'Linked directory '+dir);
}
function verify(dir,expected) {
  const left=new Map(Object.entries(expected));
  function walk(folder) {
    directory(folder);
    for(const entry of fs.readdirSync(folder)) {
      const file=path.join(folder,entry);
      const name=path.relative(dir,file).split(path.sep).join('/');
      const stat=fs.lstatSync(file);
      if(stat.isDirectory()) {
        assert.ok(Object.keys(expected).some(k=>k.startsWith(name+'/')),'Unexpected folder '+name);
        walk(file);
      } else {
        assert.ok(stat.isFile() && stat.nlink===1 && left.has(name),'Unexpected file '+name);
        assert.equal(sha(bytes(file)),left.get(name),'Digest mismatch '+name);
        left.delete(name);
      }
    }
  }
  walk(dir);
  assert.equal(left.size,0,'Missing files '+[...left.keys()].join(', '));
}

function reference(v) {
  const policy=setting(root);
  assert.equal(policy,'compatible');
  assert.equal(app.id,'local.windeck.desktop');
  assert.equal(app.repository,'Hukerr/windeck');
  assert.equal(app.sdk,'compatible');
  assert.equal(app.checkInterval,'15m');
  assert.equal(sha(bytes(path.join(vendor,trust))),baseline[trust],'SDK trust anchor changed');
  assert.equal(sha(bytes(path.join(__dirname,'quietshift-session.cjs'))),baseline[local],'Review WinDeck session');
  assert.equal(sha(JSON.stringify(app,null,2)+'\n'),baseline[auto],'Review application identity or policy');
  const opts=options(policy,app.publicKey);
  let image;
  let bridge={...baseline};
  const native={};
  if(v===BUNDLED) {
    for(const [name,hash] of Object.entries(require('../vendor/quietshift-auto/tools/files.json').nativeSha256))
      if(name.endsWith('.rs')) native[name]=hash;
  } else {
    assert.ok(opts.rule.accepts(v) && mayInstall(app,v),'Invalid tools version');
    image=forAudit(opts,v);
    assert.ok(image && image.version===v,'Missing signed tools evidence');
    // Check the shipped Node, not just the newer Node on a build machine.
    const min=JSON.parse(require('../vendor/quietshift-auto/common.cjs').wire.decode(
      image.raw,'org.quietshift.tools.v1',[opts.authority.key]).body).node;
    assert.ok(version(min).n<=version('24.24.0').n,'Upgrade the pinned Node runtime before bundling');
    bridge={};
    for(const name of [auto,trust,local,'runtime/node.exe','runtime/LICENSE']) bridge[name]=baseline[name];
    for(const [name,data] of image.files) {
      if(name.startsWith('native/')) {
        if(name.endsWith('.rs')) native[name.slice(7)]=sha(data);
      } else if(!name.startsWith('tools/')) {
        assert.ok(!Object.hasOwn(bridge,name),'Toolkit cannot replace WinDeck files');
        bridge[name]=sha(data);
      }
    }
  }
  const record={format:'windeck/build/1',policy,version:v,archive:image?.hash??null,
    native:sorted(native),bridge:sorted(bridge)};
  const id=sha(JSON.stringify(record));
  const expected=process.env.WINDECK_QS_BUILD;
  if(expected) assert.equal(id,expected,'QuietShift selection changed during this build');
  const selection={image,info:{policy,version:v,source:image?'signed':'bundled',sha256:image?.hash},
    describe:(base,names)=>image?verifiedPlan(image,base,names):undefined};
  return {record,id,selection};
}
function check(dir,ref) {
  const {record}=ref;
  const tree={};
  for(const [name,digest] of Object.entries(record.native)) tree['native/'+name]=digest;
  for(const [name,digest] of Object.entries(record.bridge))
    if(!name.startsWith('runtime/') && name!==local) tree['bridge/'+name]=digest;
  verify(dir,tree);
  assert.equal(JSON.parse(bytes(path.join(dir,'bridge/package.json'))).version,record.version);
  return ref;
}
function read() {
  directory(prepared);
  const pkg=path.join(prepared,'bridge/package.json');
  const stat=fs.lstatSync(pkg);
  assert.ok(stat.isFile() && stat.size<65536);
  return check(prepared,reference(JSON.parse(bytes(pkg)).version));
}
function prepare() {
  if(process.env.WINDECK_QS_BUILD) return read();
  fs.mkdirSync(target,{recursive:true});
  directory(target);
  const temp=fs.mkdtempSync(path.join(target,'qs-build-'));
  try {
    const dir=path.join(temp,'new');
    const {QUIETSHIFT_SIGNING_KEY:omit,GH_TOKEN:gh,GITHUB_TOKEN:token,...env}=process.env;
    const info=JSON.parse(execFileSync(process.execPath,['vendor/quietshift-auto','tools','prepare','rust',dir],
      {cwd:root,encoding:'utf8',windowsHide:true,timeout:100000,env}));
    assert.equal(info.bridgeVersion,info.version);
    const ref=check(dir,reference(info.version));
    for(const key of ['policy','version','source','sha256'])
      assert.equal(info.tools[key],ref.selection.info[key],key);
    if(fs.existsSync(prepared)) {
      directory(prepared);
      // Preserve timestamps if all selected bytes are already present.
      try {check(prepared,ref); return ref;} catch {}
      fs.renameSync(prepared,path.join(temp,'old'));
    }
    fs.renameSync(dir,prepared);
    return read();
  } finally {fs.rmSync(temp,{recursive:true,force:true,maxRetries:4});}
}
// Copy independently checked bytes into Cargo's private OUT_DIR. Never tell
// rustc to follow a source path from the network or the shared tools cache.
function compile(out) {
  const ref=fs.existsSync(prepared)?read():prepare();
  const {record,id}=ref;
  const dest=fs.mkdtempSync(path.join(out,'qs-'));
  for(const [name,digest] of Object.entries(record.native)) {
    assert.match(name,/^(?:acl\/)?[a-z][a-z0-9_]*\.rs$/);
    const data=bytes(path.join(prepared,'native',name));
    assert.equal(sha(data),digest);
    fs.mkdirSync(path.dirname(path.join(dest,name)),{recursive:true});
    fs.writeFileSync(path.join(dest,name),data,{flag:'wx'});
  }
  const source=['admin','migration','verification'].map(n=>{
    assert.ok(record.native[n+'.rs']);
    return '#[allow(dead_code)] #[path = "'+path.basename(dest)+'/'+n+'.rs"] pub(super) mod '+n+';';
  });
  fs.writeFileSync(path.join(out,'windeck_qs.rs'),source.join('\n')+'\n');
  fs.writeFileSync(path.join(out,'bridge.lock.json'),JSON.stringify(record.bridge));
  console.log('cargo:rustc-env=WINDECK_QS_BUNDLED='+record.version);
  console.log('cargo:rustc-env=WINDECK_QS_RECEIPT='+marker(id));
}
function checkImage(file,ref=read()) {
  const found=bytes(file).toString('latin1').match(/windeck\/qs-build\/1:[a-f0-9]{64}/g)??[];
  assert.deepEqual([...new Set(found)],[marker(ref.id)],'Inconsistent QuietShift build in '+file);
}
function assertSelection(info,ref=read()) {
  for(const k of ['policy','version','source','sha256']) assert.equal(info?.[k],ref.selection.info[k],
    'Signing and compilation used different QuietShift tools. Rebuild before publishing.');
}
module.exports={prepare,read,checkImage,assertSelection,prepared,verify};
if(require.main===module) {
  const [op,...args]=process.argv.slice(2);
  if(op==='compile') compile(args[0]);
  else {
    assert.ok(['prepare','audit','ci'].includes(op));
    const ref=op==='audit'?read():prepare();
    for(const file of args) checkImage(file,ref);
    if(op==='ci') fs.appendFileSync(process.env.GITHUB_ENV,'WINDECK_QS_BUILD='+ref.id+'\n');
    console.log(JSON.stringify({id:ref.id,tools:ref.selection.info,native:Object.keys(ref.record.native).length,
      files:Object.keys(ref.record.bridge).length}));
  }
}
