import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFileSync } from 'node:fs';
import { MODULES } from '../src/lib/catalog.ts';
import { getHubById, getHubAllFeatures, resolveFeatureLocation } from '../src/lib/navigation.ts';
import {
  primary, canManage, canRepair, canOpen, targets, checks, helperInstructions, requiresWorker, missingApps, padStatus, retainRequest, validPin,
} from '../src/lib/streaming.ts';

function snapshot() {
  return {
    host: {
      installed: true, executable: true, supported: true, registered: true, managed: true,
      standard: true, privateLan: true, connected: true, firewall: 'home', serviceOk: true,
      port: 47989, portsKnown: true, ports: [], service: 'Running', config: true,
      webScope: 'pc', steam: true, gpus: ['NVIDIA'], screens: 1, audio: true,
      encoder: 'h264_nvenc', padPolicy: 'all', discovery: 'ready',
    },
    access: {state: 'ready', clients: [], apps: ['Desktop', 'Steam Big Picture'], vigem: true},
    session: 'free',
  };
}

test('Streaming has a text-only entry in navigation and search, including simple mode', () => {
  const hub = getHubById('net');
  const entry = getHubAllFeatures(hub).filter(f => f.route === 'streaming');
  assert.equal(entry.length, 1);
  assert(!hub.sections.find(section => section.items.includes(entry[0])).collapsibleInSimple);
  assert.equal(resolveFeatureLocation('streaming', null).hub?.id, 'net');
  assert.equal(MODULES.filter(m => m.id === 'streaming').length, 1);
  const module = MODULES.find(m => m.id === 'streaming');
  assert.equal(entry[0].title, '串流');
  assert.equal(module.label, entry[0].title);
  assert.equal(entry[0].desc, '');
  assert.equal(module.shortDesc, '');
  assert.equal(entry[0].icon, undefined);
  assert(entry[0].keywords.includes('LinDeck'));
  assert.doesNotMatch([...entry[0].keywords, ...module.keywords].join(' '), /游戏|\bgames?\b/i);
});

test('Fresh host, startup, installation conflicts and private network boundaries', () => {
  const s = snapshot();
  const h = s.host;
  h.installed=false;
  assert.equal(primary(s),'enable');
  for (const [key,value] of Object.entries({privateLan:false,connected:false,ports:[47989],portsKnown:false,firewall:'policy',supported:false,standard:false,apollo:true,foreign:true,residue:true})) {
    const previous=h[key];
    h[key]=value;
    assert.equal(primary(s),'diagnose',key);
    h[key]=previous;
  }
  h.installed=true;
  h.service='Stopped';
  assert.equal(primary(s),'start');
  h.apollo=true;
  assert.equal(canManage(h),false);
  assert.equal(canOpen(h),false);
  assert.equal(primary(s),'diagnose');
});

test('Require authenticated management, an accessible host and a usable display before offering pairing', () => {
  const s=snapshot();
  for (const [state,label] of Object.entries({new:'initialize',trust:'trust',login:'login',unavailable:'diagnose',ready:'pair'})) {
    s.access.state=state;
    assert.equal(primary(s),label);
  }
  for (const [key,value] of Object.entries({customCert:true,discovery:'failed',config:false,screens:0,ports:[47990],firewall:'blocked',errorHint:'No encoder'})) {
    const previous=s.host[key];
    s.host[key]=value;
    assert.equal(primary(s),'diagnose',key);
    s.host[key]=previous;
  }
});

test('Repair respects session activity, UPnP, custom certificates and third-party rules', () => {
  const s=snapshot();
  s.host.firewall='missing';
  assert.equal(primary(s),'repair');
  assert(canRepair(s));
  for(const session of ['busy','unknown']) {
    s.session=session;
    assert(!canRepair(s));
    assert.equal(primary(s),'diagnose');
  }
  s.session='free'; s.host.upnp=true;
  assert(!canRepair(s));
  s.host.upnp=false; s.host.firewall='broad';
  assert(!canRepair(s));
  assert(checks(s, zh=>zh).some(c=>!c.ok && c.label==='防火墙'));
});

test('A cached host with an old installed entry can still pair and inspect without starting a worker', () => {
  const s = snapshot();
  const zh = a => a;
  assert.equal(helperInstructions(s, zh), '');
  s.workerUpdate = {version:'0.2.10', mode:'nsis'};
  assert.match(helperInstructions(s, zh), /0\.2\.10.*setup/);
  assert.match(helperInstructions(s, zh, true), /空闲/);
  assert.match(helperInstructions(s, zh, true, true), /重试更新/);
  assert(!requiresWorker(primary(s)));
  assert(canOpen(s.host));
  for (const action of ['pair','login','personalize','revoke','revokeAll','addDefaults','initialize','diagnose']) {
    assert(!requiresWorker(action));
  }
  for (const action of ['enable','repair','upgrade','trust','stop','start','manual','automatic','viGem','virtualHid','autoInstall']) {
    assert(requiresWorker(action));
  }
  s.workerUpdate.mode = 'portable';
  assert.match(helperInstructions(s, zh), /portable/);
  assert.match(helperInstructions(s, zh, true), /原便携文件不会被替换/);
  s.host.firewall = 'missing';
  assert(!canRepair(s));
  assert(requiresWorker(primary(s)));
  s.host.installed = false;
  assert(requiresWorker(primary(s)));
});

test('An approval code stays bound to one request and retains leading zeroes', () => {
  const first={id:'a',name:'Deck'}, other={id:'b',name:'Deck'};
  assert.equal(retainRequest('',[first]),'a');
  assert.equal(retainRequest('',[first,other]),'');
  assert.equal(retainRequest('b',[first,other]),'b');
  assert.equal(retainRequest('a',[other]),'');
  assert(validPin('0008'));
  for (const bad of ['４５６７','123','123456','-123','1234\n',' 123','1.23']) assert(!validPin(bad));
  const dialog=readFileSync(new URL('../src/components/panels/StreamingDialog.svelte',import.meta.url),'utf8');
  assert(!dialog.includes('pattern="[0-9]{4}"'), 'Literal braces inside a Svelte attribute break native PIN validation');
});

test('Keep existing shortcuts and prefer a licensed supported driver with a working fallback', () => {
  const s=snapshot();
  assert.deepEqual(missingApps(s),[]);
  s.access.apps=['My Game','desktop'];
  assert.deepEqual(missingApps(s),['Steam Big Picture']);
  s.host.steam=false;
  assert.deepEqual(missingApps(s),[]);
  s.access.apps=null;
  assert.deepEqual(missingApps(s),[]);
  s.access.hid=true; s.access.licensed=false;
  assert.equal(padStatus(s),'viGem');
  s.host.padPolicy='virtualhid';
  assert.equal(padStatus(s),'license');
  s.access.licensed=true;
  assert.equal(padStatus(s),'virtualHid');
  s.host.padDisabled=true;
  assert.equal(padStatus(s),'disabled');
  assert.deepEqual(targets.map(r => r.slice(1)),[[60,15],[60,8],[90,25],[60,30]]);
});
