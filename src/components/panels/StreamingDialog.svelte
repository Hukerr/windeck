<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { Loader2, ShieldCheck, X } from 'lucide-svelte';
  import { appStore } from '../../lib/stores/app.svelte';
  import { formatApiError } from '../../lib/api';
  import { retainRequest, validPin, type Choice, type Input, type Pending } from '../../lib/streaming';

  interface Props {
    action: Exclude<Choice, 'diagnose'>;
    title: string;
    target: string;
    submit: (request: Input) => void;
    close: () => void;
    fallback: () => void;
  }
  let {action, title, target, submit, close, fallback}: Props = $props();
  const t = (zh: string, en: string) => appStore.settings.language === 'en-US' ? en : zh;
  let dialog: HTMLDialogElement;
  let user = $state('');
  let secret = $state('');
  let confirmation = $state('');
  let code = $state('');
  let label = $state('Steam Deck');
  let pending = $state<Pending[]>([]);
  let selection = $state('');
  let expired = $state(false);
  let pollError = $state('');
  let disposed = false;
  let pendingPoll: Promise<void> | undefined;
  let submitting = $state(false);
  let timer: ReturnType<typeof setTimeout>;
  const pairing = $derived(action === 'pair');
  const login = $derived(action === 'login' || action === 'personalize');
  const personal = $derived(action === 'personalize');
  const requiresChoice = $derived(pending.length > 1 || expired);
  const ready = $derived(pairing ? !!selection && pending.some(v => v.id === selection) && validPin(code) && !!label.trim() && !pollError :
    login ? !!user.trim() && !!secret && (!personal || (secret.length >= 12 && secret === confirmation)) : true);

  async function poll() {
    if (disposed || submitting) return;
    try {
      const requests = await invoke<Pending[]>('streaming', { request: { kind:'pending' } });
      if (disposed) return;
      pollError = '';
      pending = requests;
      if (selection && !retainRequest(selection, pending)) {
        selection = '';
        code = '';
        expired = true;
      } else if (!expired && !selection) {
        selection = retainRequest('', pending);
        if (selection) {
          await tick();
          if (dialog?.open && document.activeElement?.tagName !== 'INPUT') dialog.querySelector<HTMLInputElement>('.pin')?.focus();
        }
      }
    } catch (error) {
      pollError = formatApiError(error);
      code = '';
    } finally {
      if (!disposed) timer = setTimeout(beginPoll, 2000);
    }
  }
  function beginPoll() { pendingPoll = poll(); }
  onMount(() => {
    dialog.showModal();
    if (pairing) beginPoll();
    return () => { disposed = true; clearTimeout(timer); secret = ''; confirmation = ''; code = ''; };
  });
  async function send(event: SubmitEvent) {
    event.preventDefault();
    if (!ready || disposed || submitting) return;
    submitting = true;
    const previous = selection;
    if (pairing && pendingPoll) await pendingPoll;
    if (disposed || !ready || selection !== previous) {
      submitting = false;
      return;
    }
    let request: Input;
    switch (action) {
      case 'pair': request = {kind: 'pair', id:selection, pin:code, name:label.trim()}; break;
      case 'personalize': request = {kind:'personalize', user, secret, confirmed:true}; break;
      case 'login': request = {kind:'login', user, secret}; break;
      case 'revoke': request = {kind:'revoke', id:target, confirmed:true}; break;
      case 'autoInstall': request = {kind:'preferences', daily:true, automatic:true, confirmed:true}; break;
      case 'initialize': case 'revokeAll': case 'addDefaults': request = {kind:action, confirmed:true}; break;
      default: request = {kind:'maintain', op:action, confirmed:true};
    }
    disposed = true;
    clearTimeout(timer);
    code = ''; secret = ''; confirmation = '';
    submit(request);
  }
  function choose(e: Event) {
    selection = (e.currentTarget as HTMLSelectElement).value;
    code = '';
    void tick().then(() => dialog?.querySelector<HTMLInputElement>('.pin')?.focus());
  }
  function explanation() {
    switch (action) {
      case 'enable': return t('将下载并验证官方 Sunshine，安装为随 Windows 启动的服务，创建本机管理账户，并只允许家庭专用网络连接。每天检查更新，安装新版前先由你决定。请在 Windows 提示时确认。', 'Download and verify Sunshine, enable its startup service, create a local account and allow your private home subnet. WinDeck checks daily and asks before installing updates. Approve the Windows prompt.');
      case 'start': return t('将启动现有串流服务。如果服务被禁用，会先改为手动启动。', 'Start the existing service. A disabled service will be set to manual first.');
      case 'stop': return t('系统会先确认串流已结束。停止服务后，掌机需要等到服务再次启动才能连接。', 'The handheld cannot connect until you restart the service. We will first check for open sessions.');
      case 'automatic': return t('以后 Windows 启动时也会启动串流服务，无需打开 WinDeck。', 'The host will start with Windows, even when WinDeck is closed.');
      case 'manual': return t('下次重启电脑后，需要手动启动串流服务。当前串流不受影响。', 'Start the host manually after reboot. Current streams will continue.');
      case 'repair': return t('将为家庭专用网络补齐必要的连接规则，并在服务停止时启动它。不会删除配对、重置配置或修改路由器。', 'Add missing private subnet rules and start a stopped service. Keep pairings, settings and router configuration.');
      case 'trust': return t('Windows 将请求授权，核对这台电脑上 Sunshine 的公开证书。不会读取私钥或更改系统信任。', 'Approve Windows access to check the local public certificate. Private keys and Windows trust remain untouched.');
      case 'initialize': return t('仅在还没有账户时，为本机创建随机管理密码，并通过当前 Windows 账户加密保存。不会覆盖旧账户。', 'Create a unique admin login only if none exists. Windows encrypts it for the current user.');
      case 'login': return t('输入已有 Sunshine 管理账户。登录成功后用当前 Windows 账户加密保存，不会改变原有设置。', 'Use your existing Sunshine login. Windows will encrypt it for this user after successful verification.');
      case 'personalize': return t('将 WinDeck 生成的随机登录信息换成你自己的用户名和密码，以后也能登录官方管理页。', 'Replace the generated credentials with a personal login for the official web console.');
      case 'revoke': return t('这台设备将无法再次连接，直到重新输入配对码。', 'This device must pair again before connecting.');
      case 'revokeAll': return t('所有掌机和其他已授权设备都将失去访问权限，之后需要逐台重新配对。确定全部解除吗？', 'Every device will lose access. You must pair each one again. Revoke all authorizations?');
      case 'addDefaults': return t('只追加缺少的 Desktop 和已安装的 Steam Big Picture 入口。已有应用和同名项目会保留。', 'Only append missing Desktop and installed Steam Big Picture shortcuts. Keep existing entries.');
      case 'upgrade': return t('WinDeck 会先确认串流已结束并备份配置，再短暂停止服务进行更新。不会自动重启电脑。', 'Check for sessions, back up the configuration and briefly stop the service for the upgrade. No automatic PC restart.');
      case 'autoInstall': return t('允许 WinDeck 在电脑空闲时自动下载、验证并更新 Sunshine。串流服务会短暂停止，Windows 仍可能请求授权。正在串流或无法确认空闲时会推迟更新。', 'Download, verify and install host updates when idle. This briefly stops the service and may require Windows approval. Updates wait until the host is confirmed idle.');
      case 'viGem': return t('安装 ViGEmBus 兼容驱动，支持 Xbox 360 和 DualShock 4。该项目已停止维护。将打开原厂安装器，请阅读许可。完成后可能需要重启。', 'Install the legacy ViGEmBus Xbox 360 and DualShock 4 driver. The project is retired. Review the vendor installer. A restart may be required.');
      case 'virtualHid': return t('安装官方 Virtual HID 驱动。手柄功能需要单独的有效许可，可在 Sunshine 管理页激活。不会自动购买，完成后可能需要重启。', 'Install Virtual HID. Gamepads require a separate license in the Sunshine console. No purchase will be made. A restart may be required.');
      default: return '';
    }
  }
</script>

<dialog bind:this={dialog} oncancel={e => {e.preventDefault(); close();}} aria-labelledby="stream-title" data-no-i18n>
  <form onsubmit={send} autocomplete="off">
    <header><h3 id="stream-title">{title}</h3><button class="icon" type="button" onclick={close} aria-label={t('关闭','Close')}><X size={18}/></button></header>
    {#if pairing}
      <p>{t('在掌机上打开 LinDeck，选择这台电脑并发起配对。将掌机显示的四位码填在这里。','On your handheld, open LinDeck and choose this PC. Start pairing, then enter the four digits shown there.')}</p>
      {#if pollError}
        <p class="error" role="alert">{pollError}</p>
      {:else if !pending.length}
        <div class="waiting" role="status"><Loader2 size={16} class="animate-spin"/>{expired ? t('原请求已过期，请在掌机上重新发起。','Request expired. Start again on the handheld.') : t('等待掌机发起配对…','Waiting for the handheld…')}</div>
      {:else if requiresChoice}
        <label>{t('请选择本次请求','Choose a request')}
          <select value={selection} onchange={choose}>
            <option value="">{t('选择要授权的掌机','Choose a handheld')}</option>
            {#each pending as device, i}<option value={device.id}>{device.name || 'Moonlight'} · {i+1}</option>{/each}
          </select>
        </label>
      {:else}
        <div class="waiting"><ShieldCheck size={16}/>{t('收到配对请求','Pairing request')} · {pending[0].name || 'Moonlight'}</div>
      {/if}
      <label>{t('掌机上的四位码','Four-digit code')}
        <input class="pin" type="password" inputmode="numeric" maxlength="4" autocomplete="off" placeholder="— — — —" value={code} oninput={e => code=e.currentTarget.value.replace(/[^0-9]/g,'').slice(0,4)} disabled={!selection || !!pollError}/>
      </label>
      <label>{t('设备名称','Device name')}<input maxlength="32" type="text" bind:value={label} /></label>
      <p>{t('只授权你手中的设备。配对后，它可以操作整台电脑。','Only approve a device you trust. It will be able to control your desktop.')}</p>
    {:else}
      <p>{explanation()}</p>
      {#if action === 'enable'}<p>{t('只在你信任的家中网络开启。手柄驱动按需另行确认。','Only enable this on a trusted home network. Optional drivers require separate approval.')}</p>{/if}
      {#if login}
        <label>{t('管理用户名','Admin username')}<input bind:value={user} autocomplete="off" maxlength="128"/></label>
        <label>{personal ? t('新密码，至少 12 位','New password, at least 12 characters') : t('管理密码','Password')}<input type="password" autocomplete="new-password" bind:value={secret}/></label>
        {#if personal}<label>{t('再次输入密码','Confirm password')}<input type="password" autocomplete="new-password" bind:value={confirmation}/></label>{/if}
      {/if}
    {/if}
    <footer>
      {#if pairing || login}<button type="button" class="link" onclick={fallback}>{t('官方管理页','Web console')}</button>{/if}
      <button type="button" onclick={close}>{t('取消','Cancel')}</button>
      <button class="primary" class:danger={action==='revoke' || action==='revokeAll'} disabled={!ready || submitting} type="submit">{pairing ? t('允许配对','Pair') : login ? t('确认并保存','Confirm and save') : action==='revokeAll' ? t('确认全部解除','Revoke all') : t('确认继续','Continue')}</button>
    </footer>
  </form>
</dialog>

<style>
  dialog { margin:auto; width:min(430px,92vw); border:1px solid var(--line-border-strong); border-radius:20px; background:var(--bg-solid); color:var(--text-ink); box-shadow:0 22px 72px #0004; font-size:14px; }
  dialog::backdrop { background:#04091970; backdrop-filter:blur(4px); }
  form { display:grid; padding:22px; gap:16px; }
  header,footer,.waiting { display:flex; align-items:center; gap:10px; }
  header { justify-content:space-between; }
  h3 { font-size:18px; line-height:1.5; font-weight:650; overflow-wrap:anywhere; }
  p { color:var(--text-muted); line-height:1.65; }
  .waiting { background:var(--accent-soft); color:var(--accent-main); border-radius:12px; padding:12px; overflow-wrap:anywhere; }
  label { display:grid; gap:6px; }
  input,select,button { font:inherit; border-radius:10px; padding:10px 13px; border:1px solid var(--line-border-strong); color:inherit; background:var(--bg-panel-alt); min-width:0; }
  input,select { width:100%; }
  .pin { font-size:24px; letter-spacing:.6em; text-align:center; padding-left:1em; font-variant-numeric:tabular-nums; }
  .pin::placeholder { letter-spacing:.15em; }
  footer { justify-content:flex-end; flex-wrap:wrap; }
  .primary { background:var(--glass-btn-pri); color:var(--accent-ink); }
  .danger { background:#bc303a; } .error { color:var(--status-danger); }
  .icon,.link { border:none; background:none; padding:4px; }
  .link { margin-right:auto; color:var(--accent-main); }
  :disabled { opacity:.5; }
</style>
