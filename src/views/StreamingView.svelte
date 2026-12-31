<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { getCurrentWebviewWindow } from '@tauri-apps/api/webviewWindow';
  import { ChevronDown, CircleAlert, CircleCheck, ExternalLink, Loader2, Monitor, MonitorPlay,
    RefreshCw, Settings2, ShieldCheck, Smartphone, Stethoscope } from 'lucide-svelte';
  import StreamingDialog from '../components/panels/StreamingDialog.svelte';
  import { api, formatApiError } from '../lib/api';
  import { appStore } from '../lib/stores/app.svelte';
  import { canManage, canOpen, canRepair, checks, helperInstructions, missingApps, padStatus, primary, requiresWorker, targets,
    type Choice, type Input, type Page, type Progress, type Session, type Snapshot } from '../lib/streaming';

  const t = (zh: string, en: string) => appStore.settings.language === 'en-US' ? en : zh;
  let info = $state<Snapshot>();
  let busy = $state(false);
  let problem = $state('');
  let notice = $state('');
  let progress = $state<Progress>();
  let modal = $state<Exclude<Choice,'diagnose'> | null>(null);
  let target = $state('');
  let targetName = $state('');
  let diagnostics = $state(false);
  let advanced = $state(false);
  let diagnosticBox = $state<HTMLDetailsElement>();
  let disposed = false;
  let polling = false;
  const action = $derived(info ? primary(info) : 'diagnose');
  const ready = $derived(action === 'pair');
  const updateFirst = $derived(!!info?.workerUpdate && requiresWorker(action));
  const assisted = $derived(!!info?.workerUpdate?.version && !!appStore.quiet?.enabled);
  const downloadLabel = $derived(assisted ? t('更新设置', 'Update settings') : t('获取新版 WinDeck', 'Get WinDeck'));
  const instructions = (s: Snapshot) => helperInstructions(s, t, assisted, appStore.quiet?.retryRequired);
  const fallbackOnly = $derived(info && (info.host.apollo || info.host.foreign || info.host.residue || !info.host.standard || !info.host.supported));
  const active = $derived(info?.session === 'busy');
  const waiting = $derived(busy || !!progress);
  const percent = $derived(progress?.total ? Math.min(100, Math.floor(100 * progress.received / progress.total)) : 0);
  const label = $derived({
    enable:t('开启串流','Enable streaming'), start:t('启动串流服务','Start streaming'),
    stop:t('停止串流服务','Stop streaming'), automatic:t('随 Windows 启动','Start with Windows'),
    manual:t('改为手动启动','Start manually'), upgrade:t('安装更新','Install update'),
    trust:t('验证本机服务','Verify host'), repair:t('一键修复','Repair'), diagnose:t('一键修复','Repair'),
    initialize:t('完成首次设置','Finish setup'), login:t('连接已有账户','Connect existing account'),
    personalize:t('设置网页登录账户','Set web login'), pair:t('配对新设备','Pair a device'),
    addDefaults:t('补齐应用入口','Add missing shortcuts'), revoke:t('解除授权','Revoke access'),
    revokeAll:t('解除全部授权','Revoke all access'), autoInstall:t('自动安装更新','Install updates automatically'),
    virtualHid:t('安装 Virtual HID','Install Virtual HID'), viGem:t('安装兼容驱动','Install legacy driver'),
  });
  const phase = $derived(({
    checking:t('正在核对官方版本…','Checking the official release…'),
    downloading:t('正在下载','Downloading') + ' ' + percent + '%',
    verifying:t('正在验证签名和安装包…','Verifying the installer and signature…'),
    authorizing:t('请确认 Windows 授权，等待操作完成…','Approve Windows access and wait for the task to finish…'),
    verifyingService:t('正在验证服务和本机连接…','Checking the service and local connection…'),
  } as Record<string,string>)[progress?.phase ?? ''] ?? t('正在处理…','Working…'));
  const invokeHost = <T,>(request: Input) => invoke<T>('streaming', { request });
  const title = $derived.by(() => {
    if (updateFirst) return t('需要更新 WinDeck 管理组件', 'Update the WinDeck helper');
    if (!info || action === 'enable') return '';
    if (active) return t('串流会话尚未结束','Streaming session open');
    if (ready) return t('串流已就绪','Ready to stream');
    if (info?.host.apollo) return t('检测到 Apollo','Apollo detected');
    if (action === 'start') return t('串流服务已停止','Streaming is off');
    if (action === 'diagnose' || action === 'repair') return t('连接需要检查','Check your connection');
    return label[action];
  });
  function description(s: Snapshot) {
    const h = s.host;
    if (updateFirst) return instructions(s);
    if (active) return t('如需维护，请先在掌机上结束串流。','End the stream on your handheld before maintenance.');
    if (ready) return t('在 LinDeck 里选择下方电脑。首次输入配对码，以后直接连接。','Choose this PC in LinDeck. Pair once and connect directly next time.');
    if (h.residue) return t('发现原有的串流文件。请用官方安装程序检查，避免覆盖已有设置。','Previous host files found. Review them with the official installer before setup.');
    if (h.apollo || h.foreign || !h.standard) return t('已保留原有的串流环境，避免重复安装或同时运行两个服务。','Existing streaming setup preserved to avoid conflicts.');
    if (!h.privateLan) return t('请连接可信的家庭网络，在 Windows 中选择“专用网络”。','Connect to a trusted home network and mark it as Private in Windows.');
    if (action === 'start') return t('保留原来的设置和配对记录。启动后，就可以从掌机发起连接。','Start the host to connect with your saved settings and paired devices.');
    if (action === 'trust') return t('需要 Windows 授权核对这台电脑上的串流服务。','Windows needs your approval to verify this PC.');
    if (action === 'initialize') return t('只需一次授权，WinDeck 就能在本机安全管理设备。','Allow WinDeck to set up local device management once.');
    return s.access.message || h.errorHint || t('先检查网络和设备，再选择需要修复的项目。','Check the network and hardware before applying a fix.');
  }
  async function run(request: Input) {
    if (busy || disposed) return;
    busy = true;
    modal = null;
    problem = ''; notice = '';
    try {
      const result = await invokeHost<Snapshot>(request);
      if (disposed) return;
      info = result;
      notice = result.message;
    } catch (error) {
      problem = formatApiError(error);
      // Re-read instead of retrying writes. The host may already have accepted a PIN.
      if (request.kind !== 'inspect') {
        try { info = await invokeHost<Snapshot>({kind:'inspect'}); } catch { /* keep the action error */ }
      }
    } finally {
      progress = undefined;
      busy = false;
    }
  }
  async function open(page: Page) {
    try { await invokeHost({kind:'open',page}); } catch (e) { problem=formatApiError(e); }
  }
  async function openWinDeck() {
    if (!info?.workerUpdate) return;
    if (assisted) { appStore.navigate('settings', 'update'); return; }
    try { await api.openReleaseUrl(info.workerUpdate.release); }
    catch (e) { problem = formatApiError(e); }
  }
  async function diagnose() {
    if (waiting) return;
    diagnostics = true;
    await run({kind:'inspect'});
    await tick();
    diagnosticBox?.scrollIntoView({block:'nearest'});
  }
  function ask(choice: Choice, id='', name='') {
    if (waiting) return;
    if (info?.workerUpdate && requiresWorker(choice)) { void openWinDeck(); return; }
    if (choice === 'diagnose') { void diagnose(); return; }
    target=id; targetName=name;
    modal=choice;
  }
  function settings(daily: boolean, automatic: boolean) {
    if (automatic) { ask('autoInstall'); return; }
    void run({kind:'preferences',daily,automatic:false,confirmed:false});
  }
  async function poll() {
    if (disposed || !info || polling || waiting || modal || document.hidden || info.host.service !== 'Running') return;
    polling = true;
    try {
      const previous = info;
      const session=await invokeHost<Session>({kind:'session'});
      if (!busy && !disposed && previous === info && !modal && session !== info.session) {
        if (session === 'unknown' || info.session === 'unknown') await run({kind:'inspect'});
        else info.session = session;
      }
    } catch { /* Another command owns this interval. */ }
    finally { polling = false; }
  }
  onMount(() => {
    if (!appStore.inTauri) { problem=t('请在 Windows 版 WinDeck 中打开串流。','Open in WinDeck on Windows.'); return; }
    let detach: undefined | (() => void);
    void getCurrentWebviewWindow().listen<Progress>('windeck://streaming-progress', ({payload}) => {
      if (disposed) return;
      progress = payload.phase === 'idle' ? undefined : payload;
      if (!progress && !busy) setTimeout(() => { if (!disposed && !modal) void run({kind:'inspect'}); }, 1000);
    }).then(unlisten => { if (disposed) unlisten(); else detach=unlisten; }).catch(() => {});
    void run({kind:'inspect'});
    const timer=setInterval(poll,10000);
    return () => { disposed=true; detach?.();clearInterval(timer); };
  });
</script>

<div class="stream mx-auto {appStore.settings.uiMode === 'simple' ? 'max-w-5xl' : 'max-w-6xl'}" data-no-i18n data-qs-busy={waiting ? 'true' : undefined}>
  {#if info || waiting}
    <section class="summary" class:compact={!title} aria-label={t('串流','Streaming')}>
      {#if info && title}
        <div class="status">
          <h2>{#if ready || active}<i class="dot"></i>{/if}{title}</h2>
          <p>{description(info)}</p>
          {#if info.host.installed && !info.host.apollo}
            <div class="pc">{t('电脑名称','PC name')} <strong>{info.access.hostName || info.host.computer}</strong></div>
          {/if}
        </div>
      {/if}
      {#if waiting}
        <div class="waiting" role="status"><Loader2 class="animate-spin" size={17}/>{info ? phase : t('正在检测这台电脑…','Checking this PC…')}</div>
        {#if progress?.phase === 'downloading'}<progress aria-label={phase} max="100" value={percent}></progress>{/if}
      {:else if updateFirst}
        <button class="primary" onclick={openWinDeck}>{downloadLabel}{#if !assisted}<ExternalLink size={14}/>{/if}</button>
      {:else if info}
        <button class="primary" onclick={() => ask(action)}>
          {fallbackOnly ? t('查看检测结果','View diagnostics') : label[action]}
        </button>
      {/if}
    </section>
  {/if}
  {#if problem}
    <div class="flash warning" role="alert"><CircleAlert size={17}/><span>{problem}</span>
      <button disabled={waiting} onclick={() => run({kind:'inspect'})}>{t('重新检测','Recheck')}</button></div>
  {:else if notice || info?.prefs.notice}
    <div class="flash" role="status"><CircleCheck size={17}/><span>{notice || info?.prefs.notice}</span></div>
  {/if}

  {#if info}
    {@const s = info}
    {@const h = s.host}
    {@const a = s.access}
    {@const prefs = s.prefs}
    {@const pad = padStatus(s)}
    {@const devices = a.clients}
    {@const gaps = missingApps(s)}
    {@const consoleAvailable = canOpen(h)}
    {@const managing = !s.workerUpdate && canManage(h)}
    {#if s.workerUpdate && !updateFirst}
      <div class="flash warning"><CircleAlert size={17}/><span>{instructions(s)}</span>
        <button disabled={waiting} onclick={openWinDeck}>{downloadLabel}{#if !assisted}<ExternalLink size={13}/>{/if}</button></div>
    {/if}
    {#if h.upnp || h.firewall === 'broad' || h.firewall === 'disabled' || h.webScope === 'wan'}
      <div class="flash warning"><ShieldCheck size={17}/><span>{t('原有网络配置可能允许家庭网络以外的访问，建议先核对防火墙和远程访问设置。','Existing rules may allow access beyond your home network. Review firewall and remote access settings.')}</span>
        <button onclick={() => api.openNativeTool('firewall')}>{t('查看规则','Review rules')}</button></div>
    {/if}
    {#if a.state === 'ready'}
      <section>
        <div class="between">
          <h3><Smartphone size={18}/>{t('已配对设备','Paired devices')}{#if devices}<span class="count">{devices.length}</span>{/if}</h3>
          <button class="link" disabled={waiting} onclick={() => run({kind:'inspect'})}><RefreshCw size={14}/>{t('刷新','Refresh')}</button>
        </div>
        {#if !devices}
          <p>{t('未能读取设备列表，请在官方管理页查看。','Device list unavailable. Check the web console.')}</p>
          <button class="link" onclick={() => open('console')}>{t('打开官方管理页','Open web console')}<ExternalLink size={13}/></button>
        {:else if !devices.length}
          <p class="empty">{t('还没有配对设备。在掌机里发起配对后，点击上方“配对新设备”。','No paired devices yet. Start pairing in LinDeck and choose Pair a device above.')}</p>
        {:else}
          {#each devices as device}
            <div class="row">
              <div class="grow"><strong>{device.name || 'Moonlight'}</strong><p>{device.enabled ? t('已授权','Authorized') : t('已停用','Disabled')}</p></div>
              <button disabled={waiting || s.session !== 'free'} onclick={() => ask('revoke',device.uuid,device.name)}>{label.revoke}</button>
            </div>
          {/each}
          {#if devices.length > 1}<button class="link danger" disabled={waiting || s.session !== 'free'} onclick={() => ask('revokeAll')}>{label.revokeAll}</button>{/if}
        {/if}
        {#if active}<p>{t('会话结束后可以解除授权。','End the session before revoking access.')}</p>{/if}
      </section>

      {#if gaps.length || (managing && !['viGem','virtualHid'].includes(pad))}
        <section>
          {#if gaps.length}
            <div class="row"><MonitorPlay size={18}/><div class="grow"><strong>{t('可添加到掌机','Available shortcuts')}</strong><p>{gaps.join(' · ')}</p></div>
              <button disabled={waiting || s.session !== 'free'} onclick={() => ask('addDefaults')}>{label.addDefaults}</button></div>
          {/if}
          {#if managing && !['viGem','virtualHid'].includes(pad)}
            <div class="row"><div class="grow"><strong>{t('掌机手柄','Gamepad support')}</strong>
              <p>{checks(s,t).at(-1)?.detail}</p></div>
              <button onclick={() => {advanced = true; void tick().then(() => document.getElementById('support-pad')?.scrollIntoView({block:'center'}));}}>{t('查看选项','Options')}</button>
            </div>
          {/if}
        </section>
      {/if}
    {/if}

    <section class="folds">
      <details bind:this={diagnosticBox} bind:open={diagnostics}>
        <summary><Stethoscope size={18}/>{t('检测并修复','Diagnose and repair')}<ChevronDown size={16} class="chevron"/></summary>
        <div class="inside">
          {#each checks(s, t) as row}
            <div class="check" class:ok={row.ok}>
              {#if row.ok}<CircleCheck size={16}/>{:else}<CircleAlert size={16}/>{/if}
              <strong>{row.label}</strong><p>{row.detail}</p>
            </div>
          {/each}
          <div class="actions">
            <button disabled={waiting} onclick={diagnose}><RefreshCw size={14}/>{t('重新检测','Recheck')}</button>
            {#if updateFirst}
              <button disabled={waiting} onclick={openWinDeck}>{downloadLabel}</button>
            {:else if action === 'enable' || action === 'start' || action === 'trust' || action === 'initialize' || action === 'login'}
              <button disabled={waiting} onclick={() => ask(action)}>{label[action]}</button>
            {:else if canRepair(s)}
              <button disabled={waiting} onclick={() => ask('repair')}>{t('补齐家庭网络规则','Repair home network rules')}</button>
            {/if}
            {#if h.firewall !== 'home' && h.installed}<button onclick={() => api.openNativeTool('firewall')}>{t('查看防火墙','Firewall')}</button>{/if}
            {#if consoleAvailable}<button onclick={() => open('logs')}>{t('查看官方诊断','Host diagnostics')}<ExternalLink size={13}/></button>{/if}
            <button class="link" onclick={() => open('instructions')}>{t('官方帮助','Official help')}<ExternalLink size={13}/></button>
          </div>
        </div>
      </details>
      <details bind:open={advanced}>
        <summary><Settings2 size={18}/>{t('高级设置','Advanced settings')}<ChevronDown size={16} class="chevron"/></summary>
        <div class="inside">
          <h4>{t('串流服务','Host service')}</h4>
          <div class="row"><Monitor size={18}/><div class="grow"><strong>Sunshine {h.version}</strong>
            <p>{h.installed ? h.root : t('还未安装','Not installed')}</p></div>
            {#if managing}
              {#if h.service === 'Running'}
                <button disabled={waiting || s.session !== 'free'} onclick={() => ask('stop')}>{label.stop}</button>
              {:else if h.service === 'Stopped'}<button disabled={waiting} onclick={() => ask('start')}>{label.start}</button>{/if}
            {/if}
          </div>
          {#if managing}
            <div class="row"><div class="grow"><strong>{label.automatic}</strong>
              <p>{t('服务在后台运行，关闭 WinDeck 窗口不影响已开启的串流。','The host runs independently of the WinDeck window.')}</p></div>
              <button class="switch" role="switch" aria-label={label.automatic} aria-checked={h.automatic} disabled={waiting} onclick={() => ask(h.automatic ? 'manual' : 'automatic')}><i></i></button>
            </div>
          {/if}
          {#if h.installed}
            {#if h.addresses?.length}<p class="small">{t('如果掌机找不到电脑，在 LinDeck 手动添加以下家庭网络地址','If discovery fails, try these LAN addresses in LinDeck')}　{h.addresses.join(' · ')}</p>{/if}
            <p class="small">{t('发现端口','Discovery port')} {h.port} · _nvstream._tcp.local · {t('本机管理','Local console')} {h.port+1}</p>
            <div class="actions">
              {#if consoleAvailable && managing && a.state==='unavailable' && !h.customCert}
                <button disabled={waiting} onclick={() => ask('trust')}>{label.trust}</button>
              {/if}
              {#if a.generated}<button disabled={waiting} onclick={() => ask('personalize')}>{label.personalize}</button>{/if}
              {#if consoleAvailable}
                <button onclick={() => open('console')}>{t('官方管理页','Web console')}<ExternalLink size={13}/></button>
                <button onclick={() => open('apps')}>{t('应用列表','Applications')}<ExternalLink size={13}/></button>
                <button onclick={() => open('pin')}>{t('官方配对页','Pairing page')}<ExternalLink size={13}/></button>
                <button onclick={() => open('logs')}>{t('诊断与日志','Logs')}<ExternalLink size={13}/></button>
              {/if}
            </div>
            {#if a.generated}<p>{t('首次使用官方管理页前，请先设置网页登录账户。WinDeck 内配对无需额外登录。','Set a web login before opening the console. Pairing in WinDeck needs no extra login.')}</p>{/if}
          {/if}
          <h4>{t('画质与显示','Video and display')}</h4>
          <p>{t('由 LinDeck 为每台电脑选择画质，电脑端按 Sunshine 配置编码。以下档位供掌机选择，不会更改 Windows 屏幕或音频设置。','Choose a per-PC profile in LinDeck. These presets do not change Windows display or audio settings.')}</p>
          <div class="presets">
            {#each targets as preset, i}
              <div><strong>{preset[0]}</strong><span>{preset[1]} FPS · {preset[2]} Mbps</span>
                <small>{[t('推荐','Recommended'), t('省带宽','Lower bandwidth'), 'OLED', t('高清','Full HD')][i]}</small></div>
            {/each}
          </div>
          <p>{t('显卡','GPU')}　{h.gpus.join(' / ') || '—'}</p>
          <p>{t('编码方式','Encoder')}　{h.configuredEncoder || t('自动选择','Automatic')}{h.encoder ? ' · ' + h.encoder : ''}</p>
          {#if consoleAvailable}<button class="link" onclick={() => open('config')}>{t('编码与显示器设置','Encoding and display settings')}<ExternalLink size={13}/></button>{/if}
          {#if managing}
            <h4 id="support-pad">{t('掌机手柄','Gamepad')}</h4>
            <p>{checks(s,t).at(-1)?.detail}</p>
            <div class="actions">
              {#if !h.vigem && a.vigem !== true && h.padPolicy !== 'virtualhid'}<button disabled={waiting || active || s.session === 'unknown'} onclick={() => ask('viGem')}>{t('兼容驱动 · 已停止维护','Legacy driver · retired')}</button>{/if}
              {#if !h.hid && a.hid !== true && h.padPolicy !== 'vigembus'}<button disabled={waiting || active || s.session === 'unknown'} onclick={() => ask('virtualHid')}>{t('Virtual HID · 需要许可','Virtual HID · license required')}</button>{/if}
              {#if consoleAvailable}
                <button class="link" onclick={() => open('config')}>{t('手柄设置','Gamepad settings')}<ExternalLink size={13}/></button>
                {#if h.hid || a.hid}<button class="link" onclick={() => open('logs')}>{t('查看或激活许可','Manage license')}<ExternalLink size={13}/></button>{/if}
              {/if}
            </div>
          {/if}
          <h4>{t('Sunshine 软件更新','Sunshine updates')}</h4>
          <div class="between"><p>{prefs.checked ? t('上次检查 ','Last checked ') + new Date(prefs.checked*1000).toLocaleString() : t('尚未检查','Not checked yet')}</p>
            <button disabled={waiting} onclick={() => run({kind:'check'})}><RefreshCw size={14}/>{t('检查更新','Check for updates')}</button>
          </div>
          {#if prefs.latest}
            <strong>{t('官方稳定版 ','Official stable release ')}{prefs.latest.version} · {prefs.latest.date}</strong>
            {#if prefs.latest.notes}<details class="notes"><summary>{t('更新说明','Release notes')}</summary><p>{prefs.latest.notes}</p></details>{/if}
            {#if s.hasUpdate && h.managed && !s.workerUpdate}
              <button disabled={waiting || !s.canUpgrade || s.session !== 'free'} onclick={() => ask('upgrade')}>{label.upgrade}</button>
              {#if !s.canUpgrade || s.session !== 'free'}<p>{h.externalState ? t('检测到自定义的配置路径，请用官方安装器更新。','Use the official installer for a custom data location.') : t('请先结束串流并确认家庭网络检查通过，再尝试更新。','End active sessions and confirm the network checks pass before updating.')}</p>{/if}
            {/if}
          {/if}
          {#if h.installed && !h.apollo}
            <div class="row"><div class="grow"><strong>{t('每日检查一次','Check daily')}</strong><p>{t('WinDeck 运行或驻留托盘时生效。','While WinDeck is running or in the tray.')}</p></div>
              <button class="switch" role="switch" aria-label={t('每日检查一次','Check daily')} aria-checked={prefs.daily} disabled={waiting} onclick={() => settings(!prefs.daily, false)}><i></i></button>
            </div>
            {#if h.managed}
              <div class="row"><div class="grow"><strong>{label.autoInstall}</strong><p>{t('仅在空闲时进行，仍需确认 Windows 授权。','Waits for idle time. Windows approval may be required.')}</p></div>
                <button class="switch" role="switch" aria-label={label.autoInstall} aria-checked={prefs.automatic} disabled={waiting || !prefs.daily || (!!s.workerUpdate && !prefs.automatic)} onclick={() => settings(true, !prefs.automatic)}><i></i></button>
              </div>
            {:else}<p>{t('原有安装请沿用原来的更新方式。','Use the original update method for this existing installation.')}</p>{/if}
          {/if}
          <div class="actions">
            <button class="link" onclick={() => open('release')}>{t('官方发布页','Official releases')}<ExternalLink size={13}/></button>
            {#if h.installed && !h.apollo}<button class="link danger" disabled={active || s.session==='unknown'} onclick={() => api.openNativeTool('installed_apps')}>{t('在 Windows 中管理或卸载','Manage or uninstall in Windows')}<ExternalLink size={13}/></button>{/if}
          </div>
        </div>
      </details>
    </section>
  {/if}
</div>
{#if modal}
  <StreamingDialog action={modal} title={modal==='revoke' ? label.revoke + ' · ' + targetName : label[modal]}
    {target} submit={request => void run(request)} close={() => modal=null}
    fallback={() => {const page = modal === 'pair' ? 'pin' : 'console'; modal=null; void open(page);}}/>
{/if}

<style>
  .stream { display:grid; gap:16px; color:var(--text-ink); font-size:14px; container-type:inline-size; }
  section,.flash { min-width:0; padding:20px 24px; background:var(--bg-panel); border:1px solid var(--line-border); border-radius:18px; box-shadow:var(--panel-highlight); }
  .summary { display:flex; flex-wrap:wrap; align-items:center; justify-content:space-between; gap:16px; }
  .summary.compact { padding:0; background:none; border:0; box-shadow:none; }
  .status { flex:1 1 24em; min-width:0; display:grid; gap:6px; }
  .pc,.waiting,h3,.flash,button,.between,.actions,.row,summary { display:flex; align-items:center; gap:9px; }
  .waiting { font-weight:600; color:var(--accent-main); }
  h2 { font-size:19px; font-weight:650; line-height:1.4; }
  h3 { font-size:17px; font-weight:620; }
  h4 { font-weight:640; margin:22px 0 12px; padding-top:20px; border-top:1px solid var(--line-border); font-size:16px; }
  h4:first-child { margin-top:0; padding-top:0; border:0; }
  .pc,p { color:var(--text-muted); line-height:1.65; }
  p,.row strong,.pc,.flash { overflow-wrap:anywhere; }
  .pc { flex-wrap:wrap; font-size:13px; } strong { color:var(--text-ink); font-weight:600; }
  button { background:var(--bg-panel-alt); color:var(--text-ink); border-radius:10px; padding:8px 13px; border:1px solid var(--line-border-strong); font-size:13px; font-weight:550; transition:background .14s; }
  button:hover:not(:disabled) { background:var(--accent-soft); border-color:var(--accent-main); }
  button:disabled { opacity:.48; }
  button.primary { background:var(--glass-btn-pri); color:var(--accent-ink); border-color:transparent; box-shadow:var(--glass-btn-shadow); font-size:14px; padding:10px 18px; }
  button.primary:hover:not(:disabled) { background:var(--glass-btn-pri); filter:brightness(1.08); }
  .link { color:var(--accent-main); padding:7px 5px; background:transparent; border-color:transparent; }
  .danger { color:var(--status-danger); }
  .dot { display:inline-block; background:var(--status-ok); border-radius:50%; width:.42em; height:.42em; margin:0 .52em .15em .1em; box-shadow:0 0 0 5px color-mix(in srgb,var(--status-ok) 14%,transparent); }
  .between,.actions,.row { flex-wrap:wrap; gap:12px; }
  .between { justify-content:space-between; }
  .actions { margin:14px 0 8px; gap:8px; }
  .row { padding:14px 0; border-bottom:1px solid var(--line-border); }
  .row:first-child { padding-top:0; }
  .row:last-child { padding-bottom:0; border:0; }
  .row p,.small { font-size:13px; }
  .grow,.flash span { flex:1; min-width:min(170px,100%); }
  .count { background:var(--accent-soft); color:var(--accent-main); display:grid; place-items:center; border-radius:10px; width:23px; height:23px; font-size:12px; }
  .flash { padding:12px 18px; color:var(--accent-main); flex-wrap:wrap; }
  .warning { color:var(--status-warn); }
  .empty { margin-top:12px; }
  .folds { padding:0 24px; }
  .folds>details+details { border-top:1px solid var(--line-border); }
  .inside { padding:0 0 20px; }
  summary { padding:17px 0; font-weight:590; list-style:none; cursor:pointer; }
  summary :global(.chevron) { margin-left:auto; color:var(--text-muted); }
  details[open]>summary :global(.chevron) { transform:rotate(180deg); }
  .check { color:var(--status-warn); display:grid; grid-template-columns:18px minmax(100px,.38fr) 1fr; align-items:baseline; padding:10px 0; gap:10px; }
  .check :global(svg) { align-self:center; }
  .check.ok { color:var(--status-ok); }
  .presets { display:grid; gap:8px; grid-template-columns:repeat(auto-fit,minmax(145px,1fr)); margin:14px 0; }
  .presets div { display:grid; gap:4px; padding:14px; background:var(--bg-panel-alt); border:1px solid var(--line-border); border-radius:12px; }
  .presets span { color:var(--text-muted); font-size:12px; } .presets small { color:var(--accent-main); font-weight:560; }
  .notes p { white-space:pre-wrap; max-height:240px; overflow:auto; font-size:13px; padding:12px; background:var(--bg-panel-alt); margin-bottom:12px; border-radius:12px; }
  .switch { padding:3px; background:var(--line-border-strong); width:43px; height:25px; border-radius:14px; }
  .switch i { width:17px; height:17px; border-radius:50%; background:white; box-shadow:0 1px 4px #0003; }
  .switch[aria-checked=true],.switch[aria-checked=true]:hover { background:var(--glass-btn-pri); justify-content:flex-end; }
  progress { width:min(100%,320px); height:7px; accent-color:var(--accent-main); }
  @container(max-width:650px) {
    .summary { align-items:stretch; flex-direction:column; }
    .status { flex:none; }
    button.primary { justify-content:center; }
    section { padding:16px; } .folds { padding:0 16px; }
    .check { grid-template-columns:18px 1fr; gap:2px 8px; }
    .check p { grid-column:2; }
  }
</style>
