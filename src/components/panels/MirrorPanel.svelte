<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { Airplay, Bluetooth, Check, Copy, MonitorSmartphone, RefreshCw, ShieldCheck, Square, Wifi } from 'lucide-svelte';
  import { appStore } from '../../lib/stores/app.svelte';
  import { bluetoothMessage, receiverMessage, type Probe } from '../../lib/mirror';

  const en = $derived(appStore.settings.language === 'en-US');
  let probe = $state<Probe>();
  let session = $state({ open: false, phase: 'off' });
  let error = $state('');
  let busy = $state(false);
  let reading = false;
  const hasDecoder = typeof VideoDecoder !== 'undefined' && typeof EncodedVideoChunk !== 'undefined';
  let quality = $state(hasDecoder ? 'smooth' : 'compatible');
  const blocked = $derived(probe?.elevated ? 'elevated' : probe && !probe.receiver ? 'missing' : '');
  const action = <T,>(op: string) => invoke<T>('mirror_action', { request: op === 'open' ? { op, quality } : { op } });

  async function status() {
    if (reading || !appStore.inTauri) return;
    reading = true;
    try { session = await action<typeof session>('status'); }
    catch { error = 'probe'; }
    finally { reading = false; }
  }
  async function perform(op: 'probe' | 'open' | 'stop') {
    if (busy || !appStore.inTauri) return;
    busy = true;
    error = '';
    try {
      if (op === 'probe') probe = await action<Probe>('probe');
      else await action(op);
      await status();
    } catch (e) { error = String(e); }
    finally { busy = false; }
  }
  onMount(() => {
    void perform('probe');
    const id = setInterval(() => { if (!document.hidden && !busy) void status(); }, 1500);
    return () => clearInterval(id);
  });
</script>

<div class="mirror-panel">
  <section class="hero">
    <div class="intro">
      <div class="eyebrow"><Airplay size={15} /> AirPlay <span></span> {en ? 'Local network' : '局域网'}</div>
      <h2>{en ? 'iPhone Mirroring' : 'iPhone 镜像'}</h2>
      <p>{en ? 'View your screen in a resizable window. Pair over Bluetooth if you also want to click, swipe or type.' : '把手机画面放到独立窗口，大小和置顶由你决定。需要点击、滑动或打字时，再连接蓝牙。'}</p>
      {#if !session.open}
        <div class="qualities" role="group" aria-label={en ? 'Video quality' : '画面模式'}>
          {#each [['smooth', en ? 'Smooth' : '流畅', '60 fps'], ['sharp', en ? 'Sharp' : '高清', '60 fps'], ['compatible', en ? 'Compatible' : '兼容', '30 fps']] as item}
            <button type="button" class:chosen={quality === item[0]} aria-pressed={quality === item[0]}
              disabled={busy || (!hasDecoder && item[0] !== 'compatible')} onclick={() => quality = item[0]}>
              {item[1]} <small>{item[2]}</small>
            </button>
          {/each}
        </div>
        <p class="quality-note">
          {quality === 'compatible' ? (en ? 'Lower resolution for older PCs. Uses the receiver decoder.' : '降低分辨率，由接收器解码，适合直传时没有画面的电脑。')
            : (en ? 'Direct H.264 · Up to ' : 'H.264 直传 · 最高 ') + (quality === 'smooth' ? '1600 × 900' : '1920 × 1080') + (en ? ' · Actual fps varies with iPhone activity.' : ' · 实际帧率随手机画面变化。')}
        </p>
      {/if}
      <div class="actions">
        <button class="primary" type="button" disabled={busy || !appStore.inTauri || (!session.open && (!probe || !!blocked))} onclick={() => perform('open')}>
          <MonitorSmartphone size={17} />
          {session.open ? (en ? 'Show viewer' : '查看镜像窗口') : (en ? 'Start receiver' : '开始接收投屏')}
        </button>
        {#if session.open}
          <button type="button" onclick={() => perform('stop')} disabled={busy}><Square size={14} />{en ? 'Stop' : '结束'}</button>
        {/if}
      </div>
    </div>
    <div class="art" aria-hidden="true">
      <div class="display"><div class="wall"><div class="mirrored"></div></div></div>
      <div class="handset"><div class="wall"></div></div>
      <div class="air"><Airplay size={22} /></div>
    </div>
  </section>
  <section class="checks">
    <div class:ready={probe?.receiver && !probe.elevated}>
      <Airplay size={17} />
      {#if !appStore.inTauri}{en ? 'Desktop app required' : '请使用 Windows 桌面版'}
      {:else if session.open}{session.phase === 'live' ? (en ? 'Mirroring' : '正在投屏') : session.phase === 'waiting' ? (en ? 'Waiting for iPhone' : '等待 iPhone 连接') : (en ? 'Viewer open' : '镜像窗口已打开')}
      {:else if !probe}{en ? 'Checking receiver…' : '正在检测接收器…'}
      {:else if blocked}{en ? 'Receiver unavailable' : '接收器不可用'}
      {:else}{en ? 'Receiver ready · Off' : '接收器就绪 · 未开启'}{/if}
    </div>
    <div class:ready={probe?.adapter === 'supported'}><Bluetooth size={17} />{bluetoothMessage(probe?.adapter ?? '', en)}</div>
    <button type="button" disabled={busy || !appStore.inTauri} onclick={() => perform('probe')}><RefreshCw size={14} />{en ? 'Check again' : '重新检测'}</button>
  </section>
  {#if error || blocked}<p class="alert" role="alert">{receiverMessage(error || blocked, en)}</p>{/if}
  <section class="guide">
    <h3>{en ? 'Connect your iPhone' : '首次连接'}</h3>
    <div class="steps">
      <article><i><Wifi size={18} /></i><div><h4>{en ? '1. Same network' : '1. 连接同一网络'}</h4>
        <p>{en ? 'Connect your iPhone to Wi-Fi. This PC can use Ethernet on the same router. Use a trusted home network.' : '手机连 Wi-Fi，电脑可以插网线。两台设备接入同一个可信的家庭网络。'}</p></div></article>
      <article><i><Copy size={17} /></i><div><h4>{en ? '2. Screen Mirroring' : '2. 打开屏幕镜像'}</h4>
        <p>{en ? 'Start the receiver. In Control Center on iPhone, tap Screen Mirroring. Choose the WinDeck name shown and enter the four digits.' : '开始接收后，在 iPhone 控制中心轻点「屏幕镜像」，选择窗口里的 WinDeck 名称，输入四位码。'}</p></div></article>
      <article><i><Bluetooth size={18} /></i><div><h4>{en ? '3. Optional controls' : '3. 按需开启反控'}</h4>
        <p>{en ? 'In the viewer choose Controls, pair with the PC, then confirm the iPhone name. Press Esc to release input.' : '在镜像窗口点「控制」，按引导配对电脑，核对手机名称后开启。按 Esc 随时退出控制。'}</p></div></article>
    </div>
    <div class="note"><ShieldCheck size={17} /><span>{en ? 'Video only. Keep iPhone unlocked. WinDeck saves no frames. Closing the viewer stops reception and input.' : '当前仅传画面，请保持 iPhone 解锁。WinDeck 不保存画面，关闭镜像窗口即停止接收和控制。'}</span></div>
    <details><summary>{en ? 'Can’t see this PC or control the phone?' : '找不到电脑，或者无法操作手机？'}</summary>
      <p><Check size={14} />{en ? 'Keep both devices on the same local network. Guest Wi-Fi, client isolation and VPNs may block discovery. If Windows asks, allow the receiver only on a trusted private network.' : '访客网络、路由器的客户端隔离和 VPN 都可能影响发现。如 Windows 弹出防火墙提示，仅允许接收器在可信的专用网络上通信。'}</p>
      <p><Check size={14} />{en ? 'If this iPhone is paired, open Controls and choose its name to request Bluetooth LE for 20 seconds. Input still requires iPhone to connect as a keyboard or pointer.' : '手机已配对时，在镜像窗口点「控制」，核对名称，点「连接已配对的 iPhone」。电脑会尝试连接 20 秒。手机接入键鼠后，再确认控制。'}</p>
      <p><Check size={14} />{en ? 'If Bluetooth already shows Connected, look for a second entry for this PC under Other Devices. Or use Accessibility → Touch → AssistiveTouch → Devices → Bluetooth Devices on iPhone. Restart discovery in the viewer without interrupting the video.' : '蓝牙显示已连接时，看看「其他设备」下是否还有一项同名电脑。也可在 iPhone「辅助功能 → 触控 → 辅助触控 → 设备 → 蓝牙设备」里连接鼠标。镜像窗口里的「重新广播」不会中断投屏。'}</p>
      <p><Check size={14} />{en ? 'Bluetooth control needs peripheral mode and iOS accessibility settings. Some iOS versions, protected video and apps limit mirroring or input.' : '反控需要电脑支持蓝牙外设模式，并在手机上开启对应辅助功能。部分 iOS 版本、受保护视频或应用可能限制投屏和操作。'}</p>
    </details>
  </section>
</div>

<style>
  .mirror-panel { display: grid; gap: 14px; color: var(--text-ink); font-size: 13px; container-type: inline-size; }
  section { background: var(--bg-panel); border: 1px solid var(--line-border); border-radius: 17px; box-shadow: var(--panel-highlight); }
  .hero { display: flex; align-items: center; justify-content: space-between; padding: 26px 30px; overflow: hidden; background: radial-gradient(ellipse at 85% 90%, #2395ee2b, transparent 50%), var(--bg-panel); }
  .intro { max-width: 465px; }
  .eyebrow, .actions, .checks, .checks > div, button, .note, article, details p { display: flex; align-items: center; gap: 9px; }
  .eyebrow { color: var(--accent-main); font-weight: 600; font-size: 12px; }
  .eyebrow span { height: 3px; width: 3px; border-radius: 50%; background: currentColor; }
  h2 { margin: 7px 0; font-size: 26px; font-weight: 680; letter-spacing: -.7px; }
  p, .note { color: var(--text-muted); line-height: 1.65; }
  .actions { margin-top: 15px; flex-wrap: wrap; }
  .qualities { display: flex; flex-wrap: wrap; gap: 5px; margin-top: 16px; }
  .qualities button { padding: 6px 10px; font-size: 12px; gap: 5px; }
  .qualities .chosen { border-color: var(--accent-main); color: var(--accent-main); background: var(--accent-soft); }
  .qualities small { font-size: 10px; opacity: .84; }
  .quality-note { margin-top: 7px; font-size: 11.5px; }
  button, summary { cursor: pointer; }
  button { color: var(--text-ink); background: var(--bg-panel-alt); border: 1px solid var(--line-border); border-radius: 10px; padding: 9px 15px; font-weight: 550; }
  button:disabled { opacity: .55; cursor: default; }
  button:hover:enabled { filter: brightness(1.09); }
  .primary { background: var(--glass-btn-pri); color: var(--accent-ink); box-shadow: var(--glass-btn-shadow); }
  .art { position: relative; width: 234px; height: 147px; flex-shrink: 0; margin: 0 18px 0 28px; }
  .display, .handset { position: absolute; padding: 5px; border: 1px solid #9eafbd; background: #152033; box-shadow: 0 11px 24px #091d3c40; }
  .display { top: 6px; right: 0; width: 198px; height: 116px; border-radius: 11px; }
  .display::after { content: ''; position: absolute; top: 100%; left: calc(50% - 26px); width: 52px; height: 20px; background: linear-gradient(#7890aa, #bacedf); clip-path: polygon(32% 0,68% 0,72% 80%,100% 90%,100% 100%,0 100%,0 90%,28% 80%); }
  .wall { display: grid; place-items: center; width: 100%; height: 100%; border-radius: 6px; background: linear-gradient(135deg, #0d1c38, #273e63); }
  .handset { bottom: 0; left: 10px; width: 57px; height: 116px; border-radius: 13px; padding: 3px; transform: rotate(-6deg); }
  .handset .wall, .mirrored { border-radius: 9px; background: radial-gradient(ellipse at 100% 90%, #153d88 23%, transparent 24%), radial-gradient(ellipse at 0 10%, #4bdedc 32%, transparent 33%), linear-gradient(35deg, #0e46b1 20%, #72c9ff 65%, #5862de); }
  .mirrored { height: 90px; width: 43px; border: 1px solid #a6e1ff66; }
  .handset::after { content: ''; position: absolute; top: 7px; left: 19px; width: 16px; height: 4px; background: #0b1a32; border-radius: 7px; }
  .air { display: grid; place-items: center; position: absolute; right: -14px; bottom: 12px; width: 44px; height: 44px; border-radius: 13px; color: white; background: linear-gradient(150deg, #34b7f0, #2962d1); box-shadow: 0 5px 11px #0562cb3b; }
  .checks { flex-wrap: wrap; padding: 12px 20px; gap: 12px 26px; color: var(--text-muted); }
  .checks .ready :global(svg) { color: var(--status-ok); }
  .checks button { padding: 5px 10px; margin-left: auto; font-size: 12px; }
  .guide { padding: 20px 24px; }
  h3 { font-size: 16px; font-weight: 650; }
  .steps { display: grid; grid-template-columns: repeat(3, 1fr); gap: 22px; margin: 20px 0; }
  article, .note, details p { align-items: start; }
  i { display: grid; flex: none; place-items: center; width: 32px; height: 32px; border-radius: 10px; background: var(--accent-soft); color: var(--accent-main); }
  h4 { font-weight: 620; font-size: 14px; margin: 4px 0 6px; }
  .note { border-top: 1px solid var(--line-border); padding-top: 14px; }
  .note :global(svg), details p :global(svg) { flex: none; margin-top: 3px; }
  details { margin-top: 12px; }
  summary { color: var(--accent-main); }
  details p { margin-top: 8px; }
  .alert { color: var(--status-warn); padding: 0 10px; }
  @container (max-width: 740px) { .steps { grid-template-columns: 1fr; gap: 12px; } .art { margin: 0 0 0 16px; transform: scale(.86); } }
  @container (max-width: 590px) { .art { display: none; } .hero, .guide { padding: 18px; } .checks { align-items: flex-start; flex-direction: column; } .checks button { margin-left: 0; } }
</style>
