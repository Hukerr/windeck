'use strict';
// Exclusive to quietshift-local. Simulate the OS installation boundary inside
// an isolated test root. Production never loads this adapter or its source.
const fs=require('node:fs'), path=require('node:path'), assert=require('node:assert/strict');
const root=path.resolve(process.argv[1],'..','..');
const bridge=path.join(root,'qs-bridge');
assert.equal(require(path.join(bridge,'quietshift.auto.json')).id,'local.windeck.acceptance');
assert.equal(process.env.WINDECK_ACCEPTANCE,'1');
const destination=path.join(bridge,'component-machine');
const {run}=require(path.join(bridge,'windeck-session.cjs'));
run({source:path.join(root,'feed','components.qsu'),
  async installMachine({files,digest,message,signature,read}) {
    const c=require(path.join(bridge,'quietshift.auto.json'));
    assert.ok(require('node:crypto').verify(null,message,c.publicKey,signature));
    fs.appendFileSync(path.join(root,'gate.log'),digest+'\n');
    if(fs.existsSync(path.join(root,'decline'))) return false;
    const out=path.join(destination,digest);
    fs.mkdirSync(path.join(out,'admin'),{recursive:true});
    assert.deepEqual(files.map(f=>f.name),['admin/worker.exe']);
    fs.writeFileSync(path.join(out,files[0].name),Buffer.concat(files[0].blocks.map(b=>read(...b))),{flag:'wx'});
    return true;
  }
}).catch(e=>{console.error(e.message);process.stdin.destroy();process.exitCode=1;});
