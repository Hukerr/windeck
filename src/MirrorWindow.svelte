<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { Airplay, Bluetooth, Check, ChevronDown, CircleStop, Copy, Hand, House, Keyboard, MousePointer2, Pin, PinOff, Proportions, RefreshCw, ShieldCheck, X } from 'lucide-svelte';
  import { bluetoothDiscovery, bluetoothFailed, canRebroadcast, connectionHint, pictureBounds, receiverMessage, supports, type Viewer, type PointerMode } from './lib/mirror';
  import { controlSurface } from './lib/mirror-controls';
  import { videoPlayer, type Picture } from './lib/mirror-video';

  let status = $state<Viewer>();
  let canvas: HTMLCanvasElement;
  let pinned = $state(false);
  let settings = $state(false);
  let busy = $state(false);
  let alert = $state('');
  let restarted = $state(false);
  let restartTimer: ReturnType<typeof setTimeout> | undefined;
  let pictured = $state(false);
  let wide = $state(false);
  let mode = $state<PointerMode>('touch');
  let epoch = $state<number | null>(null);
  let controller: ReturnType<typeof controlSurface> | undefined;
  let disposed = false;
  let lastDraw = 0;
  let fps = $state(0);
  let measured = 0;
  let intervalStart = 0;
  let player: ReturnType<typeof videoPlayer> | undefined;
  let change = 0;
  let failures = 0;
  const en = $derived(!!status?.english);
  const ble = $derived(status?.ble);
  const mask = $derived(ble?.mask ?? 0);
  const enabled = $derived(!!ble && ble.phase !== 'off');
  const link = $derived(ble?.phase ?? 'off');
  const paired = $derived(link === 'paired' && !!ble?.name && mask !== 0);
  const retry = $derived(bluetoothFailed(link));
  const discovering = $derived(bluetoothDiscovery(link));
  const restartable = $derived(canRebroadcast(link));
  const help = $derived(connectionHint(ble, en));
  const armed = $derived(epoch !== null);
  const phase = $derived(status?.phase ?? 'starting');
  const done = $derived(!['starting', 'waiting', 'live'].includes(phase));
  const viewing = $derived(phase === 'live' && pictured);
  const title = $derived(done ? (en ? 'Disconnected' : '接收已停止') : viewing ?
    (status?.live ? (en ? 'Mirroring' : '正在投屏') : (en ? 'Waiting for video' : '等待画面更新')) :
    phase === 'starting' ? (en ? 'Starting…' : '正在启动…') : (en ? 'Waiting for iPhone' : '等待 iPhone'));
  const action = <T,>(op: string, args = {}) => invoke<T>('mirror_action', { request: { op, ...args } });

  function release() {
    controller?.destroy();
    controller = undefined;
    if (epoch === null) return;
    change++;
    epoch = null;
    void action('release').catch(() => {});
  }
  function clear() {
    release();
    if (pictured) canvas.width = 0;
    pictured = false;
    player?.close();
    player = undefined;
    measured = intervalStart = fps = 0;
    settings = false;
  }
  async function refresh() {
    const version = change;
    try {
      const next = await action<Viewer>('status');
      if (disposed || version !== change) return;
      failures = 0;
      status = next;
      if (!next.ble.armed || next.ble.epoch !== epoch || !next.live || performance.now() - lastDraw > 8000) release();
      if (done) clear();
      if (next.ble.phase === 'paired' && !supports(next.ble.mask, mode)) {
        mode = supports(next.ble.mask, 'touch') ? 'touch' : 'mouse';
      }
    } catch {
      if (++failures >= 3) { clear(); alert = 'closed'; }
    }
  }
  async function perform(op: string, args = {}) {
    if (busy) return;
    busy = true;
    alert = '';
    change++;
    try {
      if (op === 'arm') {
        if (!status?.live || !pictured || !ble || !paired || !document.hasFocus() || performance.now() - lastDraw > 8000) throw Error();
        const token = ble.epoch;
        await action('arm', { epoch: token });
        if (disposed || !document.hasFocus()) { await action('release'); return; }
        epoch = token;
        settings = false;
        controller = controlSurface(canvas, mode, mask, (input) => invoke('mirror_input', { epoch: token, input }), release);
      } else {
        if (op === 'stop' || op === 'bluetooth' || op === 'fit') release();
        if (op === 'bluetooth' && retry && 'enabled' in args && args.enabled) {
          await action('bluetooth', { enabled: false });
          if (disposed) return;
        }
        await action(op, args);
        if (op === 'rebroadcast' && !disposed) {
          restarted = true;
          clearTimeout(restartTimer);
          restartTimer = setTimeout(() => { restarted = false; }, 4000);
        } else if (op === 'bluetooth' || op === 'connectPaired') restarted = false;
        if (op === 'pin') pinned = !pinned;
      }
    } catch (e) { release(); alert = op === 'arm' ? 'arm' : String(e); }
    finally {
      change++;
      busy = false;
      if (!disposed && op !== 'stop') void refresh();
    }
  }
  function controls() {
    release();
    alert = '';
    settings = !settings;
  }
  function paint(image: Picture, geometry: number[]) {
    if (disposed || done) return;
    const w = 'displayWidth' in image ? image.displayWidth : image.width;
    const h = 'displayHeight' in image ? image.displayHeight : image.height;
    const { x, y, width, height } = pictureBounds(w, h, geometry);
    if (canvas.width !== width || canvas.height !== height) {
      release();
      canvas.width = width;
      canvas.height = height;
      wide = width > height;
    }
    const context = canvas.getContext('2d', { alpha: false, desynchronized: true });
    if (!context) throw Error();
    context.drawImage(image, x, y, width, height, 0, 0, width, height);
    const now = performance.now();
    if (!intervalStart || now - lastDraw > 1500) { intervalStart = now; measured = fps = 0; }
    else if (++measured && now - intervalStart >= 1000) {
      fps = Math.round(measured * 1000 / (now - intervalStart));
      measured = 0;
      intervalStart = now;
    }
    lastDraw = now;
    if (!pictured && phase !== 'live') void refresh();
    pictured = true;
    if (alert === 'decode') alert = '';
  }
  function decodeFailed() {
    if (!disposed && !done) { release(); alert = 'decode'; }
  }
  onMount(() => {
    let ticker: ReturnType<typeof setTimeout>;
    const poll = async () => {
      if (!busy) await refresh();
      if (!disposed) ticker = setTimeout(poll, done ? 1500 : 420);
    };
    const draw = async () => {
      // One long poll at a time. Native code signals it when data arrives.
      // Drain even when minimized to keep H.264 references current.
      while (!disposed && !done) {
        try {
          const bytes = await invoke<ArrayBuffer>('mirror_frame');
          if (!disposed && !done && bytes.byteLength) {
            player ??= videoPlayer(paint, decodeFailed);
            await player.push(bytes);
          }
        } catch {
          if (disposed || done) return;
          if (pictured) decodeFailed();
          await new Promise(resolve => setTimeout(resolve, 150));
        }
      }
    };
    void poll();
    void draw();
    return () => { disposed = true; clearTimeout(ticker); clearTimeout(restartTimer); clear(); };
  });
</script>

<div class="viewer" class:armed>
  <header>
    <div class="state"><i class:on={viewing && status?.live} class:ended={done}></i><span>{title}</span>{#if fps && viewing && status?.live}<small>{fps} fps</small>{/if}</div>
    <button type="button" disabled={busy} class:active={pinned} aria-pressed={pinned} title={en ? 'Always on top' : '窗口置顶'} onclick={() => perform('pin', { enabled: !pinned })}>
      {#if pinned}<PinOff size={16} />{:else}<Pin size={16} />{/if}
    </button>
    <button type="button" disabled={busy} title={en ? 'Fit window' : '按画面调整窗口'} onclick={() => perform('fit', { wide })}><Proportions size={17} /></button>
    <button type="button" disabled={busy} class="end" title={en ? 'Stop mirroring and close' : '结束投屏并关闭'} onclick={() => perform('stop')}><CircleStop size={16} />{en ? 'Stop' : '结束'}</button>
  </header>
  <div class="stage" class:video={viewing}>
    <canvas bind:this={canvas} class:show={viewing} aria-label={en ? 'iPhone screen' : 'iPhone 画面'}></canvas>
    {#if !viewing}
      <div class="center">
        <div class="symbol">{#if done}<CircleStop size={32} />{:else}<Airplay size={32} />{/if}</div>
        {#if done}
          <h1>{title}</h1><p>{receiverMessage(phase, en)}</p>
          <p>{en ? 'Close this window and start the receiver again from Display & Devices.' : '请关闭此窗口，回到「显示与外设」重新开始接收。'}</p>
        {:else if phase === 'starting'}
          <h1>{title}</h1>
        {:else}
          <p class="label">{en ? 'Choose this receiver on iPhone' : '在 iPhone 上选择此接收器'}</p>
          <h1>{status?.name}</h1>
          {#if status?.pin}
            <div class="code"><p>{en ? 'Enter the AirPlay code on iPhone' : '请在 iPhone 输入隔空播放密码'}</p>
              <div>{#each status.pin as digit}<b>{digit}</b>{/each}</div>
            </div>
          {:else}
            <div class="hint"><Copy size={24} /><div><strong>{en ? 'Screen Mirroring' : '屏幕镜像'}</strong><p>{en ? 'Open Control Center on iPhone and tap the two overlapping rectangles.' : '打开 iPhone 控制中心，轻点两个重叠矩形的图标。'}</p></div></div>
            <p>{en ? 'Use the same local network. The four digits will appear here when you connect.' : '请连接同一局域网，发起连接后四位码会显示在这里。'}</p>
          {/if}
        {/if}
      </div>
    {/if}
    {#if viewing && !status?.live}<span class="pause">{en ? 'Waiting for a new frame · Input paused' : '正在等待新画面 · 控制已暂停'}</span>{/if}
  </div>
  {#if alert}<div role="alert">{alert === 'arm' ? (en ? 'Bring the viewer to the front and check the phone and video.' : '请让镜像窗口保持在前台，并检查手机配对和画面。') : receiverMessage(alert, en)}</div>{/if}
  {#if settings && !done}
    <section class="drawer" class:discovery={discovering} class:confirming={paired}>
      <div class="heading"><Bluetooth size={17} /><h2>{en ? 'Bluetooth control' : '蓝牙控制'}</h2>
        <button type="button" title={en ? 'Close controls' : '收起控制设置'} onclick={controls}><X size={17} /></button>
      </div>
      {#if !enabled || !paired}
        {#if !enabled}
          <p>{en ? 'AirPlay carries the picture. Start the Bluetooth input service to use your mouse or keyboard.' : 'AirPlay 负责投屏。需要鼠标或键盘时，在这里开启蓝牙配对。'}</p>
        {:else}
          <p class="accent" role="status">{help.text}</p>
        {/if}
        {#if discovering}
          <div class="guide">
            {#if help.phones.length}
              <div class="phones">
                {#each help.phones as phone (phone.key)}
                  <button type="button" class="primary connect" disabled={busy}
                    onclick={() => perform('connectPaired', { key: phone.key })}>
                    <Bluetooth size={15} /> <span>{en ? 'Connect paired ' : '连接已配对的 '}{phone.name}</span>
                  </button>
                {/each}
              </div>
              {#if !help.failed}
                <p>{en ? 'Check the phone name first. This only requests a Bluetooth LE link for 20 seconds.' : '先核对手机名称。点击后尝试连接 20 秒，不会自动控制手机。'}</p>
              {/if}
            {/if}
            {#if help.pending}
              <p>{en ? 'Keep iPhone unlocked on Settings → Bluetooth. If a second entry appears for this PC, choose it.' : '保持 iPhone 解锁，停在「设置 → 蓝牙」。如果出现第二项同名电脑，轻点它。'}</p>
            {:else if link !== 'leConnected'}
              <p>{en ? 'On iPhone go to Settings → Bluetooth → Other Devices. Select this PC if listed and check both pairing prompts.' : '也可在 iPhone「设置 → 蓝牙 → 其他设备」选择这台电脑，核对两端配对提示。'}</p>
            {/if}
            <div class="device">{status?.computer || (en ? 'This PC' : '当前电脑')}</div>
            {#if !help.pending || ble?.reconnect === 'linked'}
              <p><strong>{en ? 'Connect as a mouse' : '连接鼠标'}</strong> · {en ? 'Settings → Accessibility → Touch → AssistiveTouch → Devices → Bluetooth Devices. Select the PC and turn on AssistiveTouch.' : '设置 → 辅助功能 → 触控 → 辅助触控 → 设备 → 蓝牙设备。选择上面的电脑，打开辅助触控。'}</p>
            {/if}
          </div>
        {:else if restartable}
          <p>{en ? 'Keep iPhone unlocked. If this persists, restart discovery and choose this PC under AssistiveTouch → Devices → Bluetooth Devices.' : '保持 iPhone 解锁。如果一直没变化，点「重新广播」，再到「辅助触控 → 设备 → 蓝牙设备」选择这台电脑。'}</p>
        {/if}
        {#if retry}
          <button class="primary" type="button" disabled={busy} onclick={() => perform('bluetooth', { enabled: true })}>{en ? 'Retry Bluetooth' : '重试蓝牙'}</button>
        {/if}
        <div class="actions">
          {#if restartable && !help.pending}
            <button class:primary={!help.phones.length} type="button" disabled={busy} onclick={() => perform('rebroadcast')}><RefreshCw size={14} />{restarted && discovering ? (en ? 'Discoverable again' : '已重新广播') : (en ? 'Restart discovery' : '重新广播')}</button>
          {/if}
          <button class:primary={!enabled} type="button" disabled={busy} onclick={() => perform('bluetooth', { enabled: !enabled })}>
            {help.pending ? (en ? 'Cancel and stop Bluetooth control' : '取消尝试并关闭蓝牙控制') : enabled ? (en ? 'Stop Bluetooth' : '关闭蓝牙控制') : (en ? 'Start Bluetooth pairing' : '开启蓝牙配对')}
          </button>
        </div>
      {:else}
        <div class="peer"><Check size={16} /><strong>{ble?.name}</strong><button type="button" disabled={busy} onclick={() => perform('bluetooth', { enabled: false })}>{en ? 'Turn off' : '关闭蓝牙控制'}</button></div>
        <p>{en ? 'Check that this name belongs to the iPhone on screen. Bluetooth pairing and AirPlay are separate.' : '请核对上方蓝牙设备名称，确认它就是正在投屏的 iPhone。蓝牙与投屏分别连接。'}</p>
        {#if mask & 3}
          <div class="modes">
            <button type="button" class:active={mode === 'touch'} disabled={!supports(mask, 'touch')} onclick={() => mode = 'touch'}><Hand size={15} />{en ? 'Direct touch' : '直接触控'}</button>
            <button type="button" class:active={mode === 'mouse'} disabled={!supports(mask, 'mouse')} onclick={() => mode = 'mouse'}><MousePointer2 size={15} />{en ? 'Mouse' : '兼容鼠标'}</button>
          </div>
          {#if mode === 'touch'}<p>{en ? 'On iPhone enable Settings → Accessibility → Zoom. Use 1×. Click or drag the picture. Try Mouse if touch misses.' : '手机打开「设置 → 辅助功能 → 缩放」，保持 1 倍。可直接点击或拖动画面。位置不准时试试兼容鼠标。'}</p>
          {:else}<p>{en ? 'Enable Accessibility → Touch → AssistiveTouch. Move the phone pointer over the target, click or use the wheel.' : '手机打开「辅助功能 → 触控 → 辅助触控」。移动手机上的指针后点击，滚轮可滚动。'}</p>{/if}
        {/if}
        {#if !(mask & 3)}<p class="accent">{en ? 'No pointer connected. For mouse input, choose this PC under AssistiveTouch → Devices → Bluetooth Devices.' : '尚未接通指针。需要鼠标时，在「辅助触控 → 设备 → 蓝牙设备」中选这台电脑。'}</p>{/if}
        {#if mask & 8}<p class="keyboard"><Keyboard size={16} />{en ? 'Physical keyboard · Esc releases control' : '支持实体键盘 · Esc 退出控制'}</p>{/if}
        {#if !viewing || !status?.live}<p class="accent">{en ? 'Start mirroring to enable input.' : '手机画面出现后即可开启控制。'}</p>{/if}
        <button type="button" class="primary arm" disabled={!viewing || !status?.live || busy} onclick={() => perform('arm')}><ShieldCheck size={15} />{en ? 'Confirm iPhone and control' : '确认是这台 iPhone，开始控制'}</button>
      {/if}
    </section>
  {/if}
  {#if !done}
    <footer>
      {#if armed}
        <button type="button" class="active" onclick={release}><Check size={15} />{en ? 'Release · Esc' : '退出控制 · Esc'}</button>
        {#if mask & 4}<button type="button" title={en ? 'Home' : '主屏幕'} onclick={() => controller?.home()}><House size={16} /></button>{/if}
      {:else}
        {#if !settings && help.phones.length}
          <button type="button" class="show-paired" disabled={busy} onclick={controls}>{help.failed ? (en ? 'Input failed · See details' : '键鼠未接通 · 查看详情') : (en ? 'Connect a paired phone' : '连接已配对的手机')} ›</button>
        {:else}
          <span>{paired ? ble?.name : settings && discovering ? (en ? 'Input pending' : '键鼠未接通') : retry ? (en ? 'Bluetooth paused' : '蓝牙控制已停止') : enabled ? help.text : (en ? 'Video only' : '仅投屏')}</span>
        {/if}
      {/if}
      <button type="button" class="configure" class:active={settings} disabled={busy || phase === 'starting'} aria-expanded={settings} onclick={controls}>
        <Bluetooth size={15} />{en ? 'Controls' : '控制'}<ChevronDown size={13} />
      </button>
    </footer>
  {/if}
</div>

<style>
  .viewer { width: 100%; height: 100dvh; display: flex; flex-direction: column; background: #10151e; color: #eff4fb; font-size: 13px; line-height: 1.55; }
  header, footer, .state, button, .hint, .heading, .peer, .modes, .keyboard, .code div { display: flex; align-items: center; gap: 7px; }
  header, footer { padding: 8px 10px; flex: none; background: #161d28; }
  header { border-bottom: 1px solid #ffffff12; }
  footer { border-top: 1px solid #ffffff12; }
  footer span, .state { margin-left: 5px; color: #cad4e5; }
  .state { flex: 1; min-width: 0; }
  .state small { color: #98b2cb; flex: none; font-size: 11px; font-variant-numeric: tabular-nums; }
  @media (max-width: 365px) { .state small { display: none; } }
  .state span, footer span, .peer strong { overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
  i { width: 7px; height: 7px; border-radius: 50%; background: #67baff; flex-shrink: 0; }
  i.on { background: #58d4a3; box-shadow: 0 0 9px #58d4a357; }
  i.ended { background: #95a1b4; }
  button { flex: none; justify-content: center; padding: 7px 9px; border-radius: 8px; color: #d8e3f3; cursor: pointer; font-size: 12px; font-weight: 550; min-height: 32px; }
  button:hover:enabled { background: #ffffff12; }
  button:disabled { opacity: .45; cursor: default; }
  button:focus-visible { outline: 2px solid #80c6ff; }
  button.active, .configure { color: #88caff; background: #549fff20; }
  button.end { color: #ffaaa8; background: #ff796e13; }
  .configure, .heading button, .peer button { margin-left: auto; }
  .stage { flex: 1; min-height: 0; position: relative; display: grid; overflow: auto; background: radial-gradient(ellipse at center 34%, #1e354e 0, transparent 68%); }
  .stage.video { background: #020408; overflow: hidden; }
  canvas { display: none; position: absolute; inset: 0; width: 100%; height: 100%; object-fit: contain; pointer-events: none; }
  canvas.show { display: block; }
  .armed canvas { pointer-events: auto; touch-action: none; cursor: crosshair; }
  .armed .stage::after { content: ''; position: absolute; inset: 0; border: 1px solid #4cb1ff88; pointer-events: none; }
  .center { width: min(330px, 92%); margin: auto; padding: 18px 4px; text-align: center; }
  .symbol { display: grid; place-items: center; margin: 0 auto 18px; width: 65px; height: 65px; border-radius: 21px; color: #b7e7ff; background: linear-gradient(150deg, #3486d966, #106bc43d); border: 1px solid #6cc8ff49; }
  p { color: #b3c1d4; }
  h1 { margin: 5px 0 20px; font-size: 26px; font-weight: 675; letter-spacing: -.55px; }
  .hint, .code { border-radius: 15px; background: #ffffff0b; border: 1px solid #ffffff17; padding: 16px; margin-bottom: 14px; }
  .hint { text-align: left; gap: 14px; }
  .hint :global(svg) { flex-shrink: 0; color: #83caff; }
  .hint p { margin-top: 3px; }
  .code div { margin-top: 10px; justify-content: center; }
  .code b { background: #304966; font-size: 31px; font-variant-numeric: tabular-nums; border-radius: 9px; padding: 1px 13px; }
  .drawer { display: grid; gap: 10px; padding: 12px 17px; max-height: 54dvh; overflow: auto; flex: none; background: #1b2432; border-top: 1px solid #ffffff14; }
  .heading, .peer, .accent { color: #8dccff; }
  .arm { position: sticky; bottom: 0; box-shadow: 0 10px 0 10px #1b2432; }
  @media (max-height: 600px) {
    .confirming { max-height: 69dvh; padding: 5px 12px 8px; gap: 5px; font-size: 12px; }
    .confirming .heading { display: none; }
    .confirming .peer { min-width: 0; }
    .confirming .peer strong { min-width: 0; }
  }
  .guide { display: grid; gap: 8px; padding: 10px 12px; background: #101822; border-radius: 10px; font-size: 12px; }
  .discovery { grid-template-rows: auto auto minmax(0, 1fr) auto; }
  .discovery .guide { overflow-y: auto; scrollbar-width: thin; }
  .guide strong { color: #d8eaff; }
  .phones { display: grid; gap: 6px; min-width: 0; }
  .connect span { overflow-wrap: anywhere; }
  .connect :global(svg) { flex-shrink: 0; }
  .show-paired { min-width: 0; flex: 0 1 auto; color: #8dccff; text-align: left; }
  .actions button:not(.primary) { background: #ffffff0b; }
  @media (max-height: 600px) {
    .discovery { max-height: 65dvh; padding: 7px 12px; gap: 5px; }
    .discovery .guide { padding: 6px 10px; gap: 5px; }
  }
  .actions { display: flex; flex-wrap: wrap; gap: 6px; }
  .actions button { flex: 1 1 auto; }
  h2 { color: #edf4fc; font-size: 15px; font-weight: 620; }
  .device { text-align: center; overflow-wrap: anywhere; font-size: 16px; font-weight: 600; }
  button.primary { background: #1473da; color: white; font-size: 13px; padding: 9px; }
  button.primary:hover:enabled { background: #267de4; }
  .modes { background: #101822; padding: 4px; border-radius: 10px; }
  .modes button { flex: 1; }
  [role=alert] { padding: 7px 14px; background: #3e2e21; color: #ffd4a6; }
  .pause { position: absolute; left: 50%; transform: translateX(-50%); bottom: 12px; background: #10151ed9; color: white; padding: 6px 12px; border-radius: 24px; white-space: nowrap; }
  @media (max-height: 550px) { .symbol { display: none; } .center { padding: 10px 5px; } h1 { margin-bottom: 10px; } }
</style>
