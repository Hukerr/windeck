<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { HousePlug, LoaderCircle, QrCode, RefreshCw, Settings2, X } from 'lucide-svelte';
  import { appStore } from '../../lib/stores/app.svelte';
  import { applianceName, issueText, recoveryDelay, washerSettingsMatch,
    type HomeConnection, type Adjustment, type Appliance, type Change, type HomeRequest, type HomeSnapshot, type LoginCode } from '../../lib/mijia';
  import mijiaLicense from '../../../src-tauri/src/mijia/THIRD_PARTY_LICENSE?raw';
  import MijiaDevice from './MijiaDevice.svelte';
  import MijiaWasher from './MijiaWasher.svelte';
  import MijiaDirectory from './MijiaDirectory.svelte';
  import MijiaGeneric from './MijiaGeneric.svelte';

  let { title, editing, accent }: { title: string | null; editing: boolean; accent: string } = $props();
  const english = $derived(appStore.settings.language === 'en-US');
  const t = (zh: string, en: string) => english ? en : zh;
  const call = <T,>(request: HomeRequest) => invoke<T>('mijia', { request });
  const wait = (ms: number) => new Promise(resolve => setTimeout(resolve, ms));
  let dialog: HTMLDialogElement;
  let directory: HTMLDialogElement;
  let browsing = $state(false);
  let home = $state<HomeSnapshot | null>(null);
  let busy = $state<'refresh' | 'login' | 'finish' | 'control' | 'settings' | null>(null);
  let page = $state<'login' | 'account' | 'appliance' | 'disconnect' | null>(null);
  let selected = $state('');
  let problem = $state<string | null>(null);
  let commandIssue = $state<string | null>(null);
  let submitted = $state(false);
  let favoriteError = $state<string | null>(null);
  let refreshingField = $state(false);
  let lastRead = $state(0);
  let remember = $state(false);
  let qr = $state<LoginCode | null>(null);
  let seconds = $state(0);
  let loginError = $state<string | null>(null);
  let generation = 0;
  let expiry = 0;
  let alive = false;
  let failures = 0;
  let retryId: number | undefined;
  const locked = $derived(busy === 'control' || busy === 'finish' || busy === 'settings');
  const appliance = $derived(home?.devices.find(d => d.key === selected));
  const lastTime = $derived(lastRead ? new Date(lastRead).toLocaleTimeString(english ? 'en-GB' : 'zh-CN', {hour:'2-digit', minute:'2-digit', hour12:false}) : '');
  const controlsBlocked = $derived(!!busy || !!problem || commandIssue === 'uncertain' || commandIssue === 'partial' || commandIssue === 'unconfirmed' || commandIssue === 'pendingRead');
  const manageLabel = $derived(t('管理米家连接', 'Manage Xiaomi Home'));
  const directoryIssue = $derived(problem ?? favoriteError);
  const refreshLabel = $derived(t('刷新设备', 'Refresh appliances'));
  const codeLabel = $derived(t('打开米家 App 扫码登录', 'Scan with Xiaomi Home'));
  const noDevices = $derived(t('尚未找到设备。请检查账号、地区和设备共享权限。', 'No devices found. Check your account, region and sharing permissions.'));
  const titleText = $derived(page === 'appliance' && appliance ? applianceName(appliance, t)
    : page === 'login' ? codeLabel : page === 'disconnect' ? t('断开米家连接', 'Disconnect Xiaomi Home') : manageLabel);

  function failCode(e: unknown) { return typeof e === 'string' && !e.includes(' ') ? e : 'network'; }
  async function inspect(key: string) {
    const item = await call<Appliance>({ kind: 'inspect', key });
    if (!alive || item.key !== key || !home) return;
    const index = home.devices.findIndex(d => d.key === key);
    if (index >= 0) home.devices[index] = item;
  }

  async function loadPanel(key: string) {
    busy = 'refresh';
    refreshingField = true;
    try { await inspect(key); }
    catch (e) {
      problem = failCode(e);
      if (problem === 'session') home = null;
    } finally {
      refreshingField = false;
      busy = null;
    }
  }

  async function favorite(d: Appliance) {
    if (!home || busy || editing || problem || page) return;
    busy = 'settings';
    favoriteError = null;
    const enabled = !d.favorite;
    try {
      await call({ kind: 'favorite', key: d.key, enabled });
      d.favorite = enabled;
    } catch (e) { favoriteError = failCode(e); }
    finally { busy = null; }
  }

  // Navigation can unmount the dashboard during its initial cloud read.
  // Only retry local contention here. Never repeat an appliance command.
  async function read<T>(kind: 'connection' | 'snapshot') {
    for (let attempt = 0; ; attempt++) {
      try { return await call<T | null>({ kind }); }
      catch (e) {
        if (e !== 'busy' || attempt >= 12) throw e;
        await wait(Math.min(800, 150 * (attempt + 1)));
        if (!alive) return null;
      }
    }
  }

  async function readDevices() {
    try {
      // Recover the local login before asking the cloud for devices. A slow
      // network after handoff is not a reason to start a new QR login.
      const firstRead = !home;
      if (firstRead) {
        const local = await read<HomeConnection>('connection');
        if (!alive) return;
        home = local ? { ...local, devices: [] } : null;
      }
      let result: HomeSnapshot | null = null;
      if (home) {
        try { result = await read<HomeSnapshot>('snapshot'); }
        catch (e) {
          // Confirm a rejected first read once, independently of any write.
          if (e !== 'session' || !firstRead) throw e;
          await wait(1500);
          if (!alive) return;
          result = await read<HomeSnapshot>('snapshot');
        }
      }
      if (!alive) return;
      home = result;
      failures = 0;
      favoriteError = null;
      const opened = page === 'appliance' && result?.devices.find(d => d.key === selected);
      if (opened && opened.generic && !opened.generic.loaded && opened.online !== false) {
        await inspect(opened.key);
      }
      lastRead = result ? Date.now() : 0;
      problem = null;
    } catch (e) {
      problem = failCode(e);
      if (problem === 'session' || problem === 'storage') home = null;
    }
  }

  function clearRetry() {
    if (retryId !== undefined) window.clearTimeout(retryId);
    retryId = undefined;
  }

  function recover() {
    if (!alive || editing || page || browsing || busy ||
        document.visibilityState !== 'visible' || recoveryDelay(problem, 0) === null) return;
    void refresh();
  }

  async function refresh() {
    if (!appStore.inTauri || busy || editing || !alive || page === 'login') return;
    clearRetry();
    busy = 'refresh';
    commandIssue = null;
    submitted = false;
    try { await readDevices(); } finally { busy = null; }
    const delay = recoveryDelay(problem, failures);
    if (alive && delay !== null && !page && !browsing) {
      failures++;
      retryId = window.setTimeout(recover, delay);
    }
  }

  function open(next: 'account' | 'appliance' | 'login', key = '') {
    if (editing || busy) return;
    selected = key;
    commandIssue = null;
    submitted = false;
    loginError = null;
    page = next;
    dialog.showModal();
    dialog.scrollTop = 0;
    if (next === 'login') {
      remember = home?.remembered ?? false;
      void signIn();
    }
    const d = home?.devices.find(item => item.key === key);
    if (next === 'appliance' && d?.generic && d.online !== false && !problem) void loadPanel(key);
  }

  function browse() {
    if (!home || editing || busy) return;
    browsing = true;
    directory.showModal();
    directory.scrollTop = 0;
  }

  // Keep room, search and scroll position when a device sheet opens above the list.
  $effect(() => {
    if (browsing && !home && directory.open) directory.close();
  });

  function dialogKey(event: KeyboardEvent & { currentTarget: HTMLDialogElement }) {
    event.stopPropagation();
    if (event.key !== 'Escape' || event.defaultPrevented || event.isComposing) return;
    // WebView2 can group nested dialogs into one native Escape dismissal.
    event.preventDefault();
    if (!event.repeat && !locked) event.currentTarget.close();
  }

  function forgetCode() {
    ++generation;
    const id = qr?.id;
    qr = null;
    if (id) void call({ kind: 'cancel', id }).catch(() => {});
    if (busy === 'login') busy = null;
  }

  function closed() {
    if (dialog.open) return;
    if (page === 'login') forgetCode();
    remember = false;
    page = null;
    selected = '';
    commandIssue = null;
    submitted = false;
    loginError = null;
  }

  async function signIn() {
    if (busy || !alive || !appStore.inTauri) return;
    clearRetry();
    page = 'login';
    loginError = null;
    busy = 'login';
    const run = ++generation;
    const active = () => alive && generation === run && dialog.open && page === 'login';
    try {
      const code = await call<LoginCode>({ kind: 'begin' });
      if (!active()) {
        void call({ kind: 'cancel', id: code.id }).catch(() => {});
        return;
      }
      qr = code;
      seconds = code.seconds;
      expiry = Date.now() + seconds * 1000;
      while (active()) {
        if (Date.now() >= expiry) throw 'expired';
        const confirmed = await call<boolean>({ kind: 'poll', id: code.id });
        if (!active()) return;
        if (confirmed) {
          busy = 'finish';
          await call({ kind: 'finish', id: code.id, remember });
          qr = null;
          home = { remembered: remember, devices: [], alerts: false };
          page = 'account';
          await readDevices();
          if (home?.devices.length && dialog.open) dialog.close();
          return;
        }
        await wait(900);
      }
    } catch (e) {
      if (active()) {
        loginError = failCode(e);
        forgetCode();
        busy = null;
      }
    } finally {
      if (generation === run) busy = null;
    }
  }

  async function disconnect() {
    if (busy) return;
    busy = 'settings';
    try {
      clearRetry();
      await call({ kind: 'disconnect' });
      failures = 0;
      home = null;
      favoriteError = null;
      remember = false;
      lastRead = 0;
      problem = null;
      dialog.close();
    } catch (e) {
      problem = failCode(e);
      page = 'account';
    } finally { busy = null; }
  }

  async function setRemembered(enabled: boolean) {
    if (!home || busy) return;
    busy = 'settings';
    commandIssue = null;
    try {
      await call({ kind: 'remember', enabled });
      home.remembered = enabled;
    } catch (e) { commandIssue = failCode(e); }
    finally { busy = null; }
  }

  async function setAlerts(enabled: boolean) {
    if (!home || busy) return;
    busy = 'settings';
    try {
      await call({ kind: 'alerts', enabled, english });
      home.alerts = enabled;
    } catch (e) { commandIssue = failCode(e); }
    finally { busy = null; }
  }

  function editingDevice() {
    if (controlsBlocked) return;
    submitted = false;
    commandIssue = null;
  }

  async function control(control: Change | Adjustment) {
    if (controlsBlocked || page !== 'appliance' || appliance?.key !== control.key ||
      control.revision !== appliance.revision || !dialog.open) return;
    const target = 'field' in control ? appliance.generic?.fields.find(f => f.id === control.field) : undefined;
    if ('field' in control && !target?.writable) return;
    busy = 'control';
    commandIssue = null;
    submitted = false;
    try {
      if ('field' in control) await call({ kind: 'adjust', change: control });
      else await call({ kind: 'control', control });
      submitted = true;
      await wait(1400);
    } catch (e) {
      commandIssue = failCode(e);
    } finally {
      if (alive) await readDevices();
      if (submitted && !problem && target && !target.action &&
          appliance?.generic?.fields.find(f => f.id === target.id)?.value !== control.value) {
        commandIssue = 'pendingRead';
        submitted = false;
      }
      if (submitted && 'changes' in control && control.changes && !problem && !washerSettingsMatch(appliance, control.changes)) {
        // A cloud acknowledgement can precede a change at the appliance.
        // Keep the draft visible and never send a follow-up automatically.
        commandIssue = 'unconfirmed';
        submitted = false;
      }
      busy = null;
      await tick();
      if (dialog?.open) dialog.scrollTop = 0;
    }
  }

  onMount(() => {
    alive = true;
    if (appStore.inTauri && !editing) void refresh();
    const reread = () => {
      // Keep an open confirmation or an unresolved command error until user action.
      if (document.visibilityState !== 'visible') return;
      if (problem && recoveryDelay(problem, 0) !== null) { recover(); return; }
      if (!home || Date.now() - lastRead < 45_000 || problem === 'session') return;
      if (!page || (page === 'appliance' && !commandIssue && !dialog.querySelector('[data-mi-review]'))) {
        void refresh();
      }
    };
    const timer = window.setInterval(reread, 60_000);
    const clock = window.setInterval(() => {
      if (!qr || busy !== 'login') return;
      seconds = Math.max(0, Math.ceil((expiry - Date.now()) / 1000));
      if (seconds === 0) { loginError = 'expired'; forgetCode(); }
    }, 1000);
    document.addEventListener('visibilitychange', reread);
    window.addEventListener('online', recover);
    return () => {
      alive = false;
      clearRetry();
      window.removeEventListener('online', recover);
      forgetCode();
      window.clearInterval(timer);
      window.clearInterval(clock);
      document.removeEventListener('visibilitychange', reread);
    };
  });
  // A widget can be added while the dashboard layout editor is still active.
  $effect(() => {
    if (!editing && alive && !home && !problem && !busy && !lastRead && page === null) {
      // Read on leaving edit mode, not on every signed-out render.
      if (wasEditing) { wasEditing = false; void refresh(); }
    }
    if (editing) wasEditing = true;
  });
  let wasEditing = false;
</script>

<section data-no-i18n class="mi" style:--mi-accent={accent} data-qs-busy={locked ? true : undefined}>
  <header>
    <span class="logo"><HousePlug size={17} /></span>
    <h3>{title || t('米家', 'Xiaomi Home')}</h3>
    {#if home || problem}
      <span class="timestamp">{lastTime}</span>
      <button type="button" class="icon" aria-label={refreshLabel} title={refreshLabel} disabled={!!busy || editing} onclick={refresh}>
        <RefreshCw size={15} class={busy === 'refresh' ? 'animate-spin' : ''} />
      </button>
      <button type="button" class="icon" aria-label={manageLabel} title={manageLabel} disabled={!!busy || editing} onclick={() => open('account')}>
        <Settings2 size={16} />
      </button>
    {:else}<span class="badge">{t('实验功能', 'Experimental')}</span>{/if}
  </header>
  {#if problem}<p class="warning" role="alert">{issueText(problem, t)}</p>{/if}
  {#if home?.partial && !problem}<p class="note">{t('部分家庭或设备未能加载，请稍后刷新。', 'Some homes or devices could not be loaded. Refresh later.')}</p>{/if}
  {#if home?.devices.length}
    <MijiaDirectory devices={home.devices} stale={!!problem} disabled={editing || !!busy} {t}
      onOpen={key => open('appliance', key)} onMore={browse} />
  {:else if busy === 'refresh'}
    <p class="empty" role="status"><LoaderCircle size={17} class="animate-spin" />{t('正在读取连接状态…', 'Checking connection…')}</p>
  {:else if problem && problem !== 'session'}
    <div class="intro">
      <button type="button" class="secondary" disabled={editing || !!busy} onclick={refresh}>
        <RefreshCw size={14} />{t('重新连接', 'Reconnect')}
      </button>
    </div>
  {:else if home}
    <p class="empty">{noDevices}</p>
  {:else}
    <div class="intro">
      <div class="copy">
        <p>{appStore.inTauri ? t('连接后可查看和控制有权限的米家设备。', 'Connect to view and control supported devices.') : issueText('platform', t)}</p>
        <button type="button" class="primary" disabled={editing || !!busy || !appStore.inTauri} onclick={() => open('login')}>
          <QrCode size={16} />{t('扫码连接米家', 'Connect Xiaomi Home')}
        </button>
        <span class="note">{t('中国大陆地区 · 可用功能取决于型号与账号权限', 'Mainland China · Features vary by model and account')}</span>
      </div>
    </div>
  {/if}

  <dialog bind:this={directory} class="directory" aria-labelledby="mi-directory-title"
    onclose={() => browsing = false} oncancel={e => { if (locked) e.preventDefault(); }}
    onkeydown={dialogKey} onclick={e => { if (!locked && e.target === directory) directory.close(); }}>
    <div class="sheet">
      <header>
        <span class="logo"><HousePlug size={18} /></span>
        <h2 id="mi-directory-title">{t('全部设备', 'All devices')}</h2>
        <span class="timestamp">{lastTime}</span>
        <button type="button" class="icon" aria-label={refreshLabel} title={refreshLabel} disabled={!!busy} onclick={refresh}>
          <RefreshCw size={15} class={busy === 'refresh' ? 'animate-spin' : ''} />
        </button>
        <button type="button" class="icon" disabled={locked} aria-label={t('关闭', 'Close')} onclick={() => directory.close()}><X size={18} /></button>
      </header>
      {#if directoryIssue}<p class="warning" role="alert">{issueText(directoryIssue, t)}</p>{/if}
      {#if browsing && home}
        {#if home.partial && !problem}<p class="note">{t('部分家庭或设备未能加载，请稍后刷新。', 'Some homes or devices could not be loaded. Refresh later.')}</p>{/if}
        <MijiaDirectory devices={home.devices} center stale={!!problem} disabled={editing || !!busy} {t}
          onOpen={key => open('appliance', key)} onFavorite={favorite} />
      {/if}
    </div>
  </dialog>

  <dialog bind:this={dialog} class:wide={page === 'appliance' && !!appliance?.washer} aria-labelledby="mi-title" onclose={closed} oncancel={e => { if (locked) e.preventDefault(); }}
    onkeydown={dialogKey} onclick={e => { if (!locked && e.target === dialog) dialog.close(); }}>
    <div class="sheet">
      <header>
        <span class="logo"><HousePlug size={18} /></span>
        <h2 id="mi-title">{titleText}</h2>
        <button type="button" class="icon" disabled={locked} aria-label={t('关闭', 'Close')} onclick={() => dialog.close()}><X size={18} /></button>
      </header>
      {#if page !== 'login' && problem}<p role="alert" class="warning">{issueText(problem, t)}</p>{/if}
      {#if commandIssue}<p role="alert" class="warning">{issueText(commandIssue, t)}</p>{/if}
      {#if page === 'login'}
        <div class="login">
          <p>{t('在手机上打开米家，点右上角「＋」里的「扫一扫」，核对后确认登录。', 'In Xiaomi Home, tap + and Scan, then verify and confirm the sign-in on your phone.')}</p>
          {#if loginError}
            <p class="warning" role="alert">{issueText(loginError, t)}</p>
            <button type="button" class="primary" onclick={signIn}><RefreshCw size={15} />{t('刷新二维码', 'New code')}</button>
          {:else if qr && busy === 'login'}
            <img src={'data:image/png;base64,' + qr.png} alt={t('小米账号登录二维码', 'Xiaomi account sign-in code')} width="216" height="216" draggable="false" />
            <span class="counter">{t('请勿分享二维码', 'Keep this code private')} · {Math.floor(seconds / 60)}:{String(seconds % 60).padStart(2, '0')}</span>
          {:else}
            <div class="empty" role="status"><LoaderCircle size={18} class="animate-spin" />{t('正在连接小米…', 'Connecting to Xiaomi…')}</div>
          {/if}
          <label><input type="checkbox" bind:checked={remember} disabled={locked} />{t('在此电脑上记住登录', 'Remember me on this PC')}</label>
          <p class="note">{t('仅限中国大陆。WinDeck 通过非公开接口读取米家设备及房间。打开通用设备时会向 miot-spec.org 查询该产品的公开规格。勾选后由 Windows 加密保存登录和收藏，否则退出程序即清除。重新扫码会替换当前登录及收藏。', 'Mainland China only. WinDeck reads devices and rooms via an unofficial cloud interface. Opening a generic device requests its public model specification from miot-spec.org. Windows encrypts remembered sessions and favorites. Otherwise both expire on exit. Scanning again replaces both.')}</p>
        </div>
      {:else if page === 'appliance'}
        {#if busy === 'control' || (submitted && !problem)}
          <p class="notice" role="status">{busy === 'control' ? t('正在核对设备并刷新状态…', 'Checking the appliance and refreshing…')
            : t('米家已接收指令，请以设备实际状态为准。', 'Xiaomi accepted the request. Check the actual appliance state.')}</p>
        {/if}
        {#if appliance}
          {#if refreshingField}
            <p class="empty" role="status"><LoaderCircle size={17} class="animate-spin" />{t('正在匹配型号并读取设备功能…', 'Matching the model and reading controls…')}</p>
          {:else if appliance.generic}
            {#key appliance.revision}
              <MijiaGeneric device={appliance} {t} blocked={controlsBlocked} onEdit={editingDevice} onChange={control} />
            {/key}
          {:else if appliance.washer}
            {#key appliance.key}
              <MijiaWasher device={appliance} {t} blocked={controlsBlocked} onEdit={editingDevice} onChange={control} />
            {/key}
          {:else}
            {#key appliance.revision}
              <MijiaDevice device={appliance} {t} blocked={controlsBlocked} onChange={control} />
            {/key}
          {/if}
        {:else if !problem}<p>{t('设备已不可用，请核对共享权限。', 'Appliance unavailable. Check sharing access.')}</p>{/if}
        <footer><span class="note">{appliance?.model || ''} · {lastTime}</span>
          <button type="button" class="secondary" disabled={!!busy} onclick={refresh}><RefreshCw size={13} class={busy === 'refresh' ? 'animate-spin' : ''} />{t('刷新', 'Refresh')}</button>
        </footer>
      {:else if page === 'account'}
        {#if home}
          <p>{problem ? t('米家 · 中国大陆', 'Xiaomi Home · Mainland China') : t('已连接米家 · 中国大陆', 'Connected · Mainland China')} · {home.remembered ? t('已记住登录', 'Remembered') : t('仅本次运行', 'This session')}</p>
          <label class="alerts"><input type="checkbox" checked={home.remembered} disabled={!!busy} onchange={e => { const next = e.currentTarget.checked; e.currentTarget.checked = !next; void setRemembered(next); }} />
            {t('在此电脑上记住登录', 'Remember me on this PC')}
          </label>
          <p class="note">{t('勾选后，Windows 会加密保存登录和收藏，重启后也能使用。取消勾选会立即删除本机保存的登录和收藏，本次运行中仍可使用。', 'Windows encrypts your sign-in and favorites for the next launch. Unchecking removes the saved copy immediately and keeps you signed in until you quit.')}</p>
          {#if !home.devices.length && !problem}<p class="note" role="status">{noDevices}</p>{/if}
          <p class="note">{t('设备功能取决于型号、网络和共享权限。打开通用面板时，WinDeck 会向 miot-spec.org 查询产品规格。收藏随本次登录保存，重新扫码后重置。', 'Controls depend on model, connection and shared access. Opening a generic panel requests its public model specification from miot-spec.org. Favorites reset on a new sign-in.')}</p>
          <label class="alerts"><input type="checkbox" checked={home.alerts} disabled={!!busy} onchange={e => { const next = e.currentTarget.checked; e.currentTarget.checked = !next; void setAlerts(next); }} />
            {t('本次运行期间接收桌面提醒', 'Desktop alerts for this session')}
          </label>
          <p class="note">{t('开启后每分钟查询一次，托盘运行时也会提醒洗衣完成、烧水完成、耗材不足和设备故障。退出程序或移除组件后停止。', 'Check every minute, including in the tray, for finished cycles, low supplies and faults. Stops when you exit or remove the widget.')}</p>
        {/if}
        <p class="note">{t('断开连接将清除此电脑上的米家登录信息和收藏。', 'Disconnect to clear the local sign-in and your device favorites.')}</p>
        <footer>
          <button type="button" class="secondary danger" disabled={!!busy} onclick={() => page = 'disconnect'}>{t('断开连接', 'Disconnect')}</button>
          <button type="button" class="primary" disabled={!!busy} onclick={() => { remember = home?.remembered ?? false; void signIn(); }}><QrCode size={15} />{t('重新扫码', 'Scan again')}</button>
        </footer>
      {:else if page === 'disconnect'}
        <p>{t('将清除此电脑上的米家登录信息和收藏，并停止提醒。手机上的账号、共享关系和电器运行状态都不会改变。', 'Clear the sign-in and favorites on this PC and stop alerts. Your phone, device sharing and running appliances are unaffected.')}</p>
        <footer>
          <button type="button" class="secondary" disabled={!!busy} onclick={() => page = 'account'}>{t('取消', 'Cancel')}</button>
          <button type="button" class="primary" disabled={!!busy} onclick={disconnect}>{t('确认断开', 'Disconnect now')}</button>
        </footer>
      {/if}
      {#if page === 'login' || page === 'account'}
        <details class="note mt-3">
          <summary class="cursor-pointer">{t('开源许可', 'Open source license')} · mijia-skill</summary>
          <pre class="mt-2 whitespace-pre-wrap break-words select-text">{mijiaLicense}</pre>
        </details>
      {/if}
    </div>
  </dialog>
</section>

<style>
  .mi { container-type: inline-size; padding: 15px; color: var(--text-ink); font-size: 13px; }
  header, button, .logo, .empty, footer, label { display: flex; align-items: center; gap: 8px; }
  header { gap: 6px; }
  .logo, .icon { width: 29px; height: 29px; justify-content: center; flex: none; border-radius: 10px; }
  .logo { background: var(--mi-accent); color: white; margin-right: 3px; }
  .icon, .secondary { color: var(--text-muted); }
  .icon:hover, .secondary:hover { background: var(--accent-soft); color: var(--accent-main); }
  h3 { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  h2, h3 { flex: 1; font-size: 15px; font-weight: 650; min-width: 0; }
  .badge, .timestamp, .note, .counter { color: var(--text-subtle); font-size: 12px; }
  .badge { padding: 2px 7px; border: 1px solid var(--line-border); border-radius: 7px; font-size: 11px; }
  .timestamp, .counter { font-variant-numeric: tabular-nums; }
  button, label { cursor: pointer; }
  button:disabled { cursor: default; opacity: .55; }
  .mi > .note { margin-top: 10px; }
  .intro { display: flex; align-items: center; margin-top: 12px; }
  .copy { display: flex; flex-direction: column; gap: 12px; align-items: flex-start; }
  .copy .note { font-size: 11.5px; }
  p { line-height: 1.6; color: var(--text-muted); overflow-wrap: anywhere; }
  .empty, .warning, .notice { margin-top: 12px; }
  .danger, .warning { color: var(--status-danger); }
  .primary, .secondary { border-radius: 10px; padding: 8px 13px; font-weight: 550; }
  .secondary { border: 1px solid var(--line-border-strong); }
  .primary { color: var(--accent-ink); background: var(--glass-btn-pri); box-shadow: var(--glass-btn-shadow); }
  .primary:enabled:hover { filter: brightness(1.07); }
  dialog { margin: auto; width: min(448px, 92vw); max-height: calc(100dvh - 36px); overflow-y: auto; overscroll-behavior: contain; background: var(--bg-solid); color: var(--text-ink); border: 1px solid var(--line-border); border-radius: 20px; box-shadow: 0 24px 80px #0004; }
  dialog.directory { width: min(900px, 94vw); }
  .directory .sheet { container-type: inline-size; }
  dialog.wide { width: min(686px, 94vw); }
  dialog.wide footer { margin-top: 8px; }
  dialog::backdrop { background: #07112678; backdrop-filter: blur(4px); }
  .sheet { padding: 20px 22px; }
  .sheet header { margin-bottom: 18px; }
  @media (max-height: 640px) {
    .sheet { padding: 14px 18px; }
    .sheet header { margin-bottom: 10px; }
    .sheet footer { margin-top: 10px; }
  }
  h2 { font-size: 17px; overflow-wrap: anywhere; }
  .sheet .warning, .notice { padding: 10px; background: var(--bg-panel); border-radius: 9px; margin: 0 0 12px; }
  .login { display: flex; flex-direction: column; align-items: center; gap: 12px; }
  .login img { padding: 10px; border-radius: 12px; background: white; width: min(228px, 44dvh); height: auto; image-rendering: pixelated; }
  .login .counter { margin-top: -6px; }
  input { accent-color: var(--accent-main); }
  .sheet > .note { margin-top: 9px; }
  footer .note { min-width: 0; overflow-wrap: anywhere; }
  .alerts { margin-top: 18px; font-weight: 600; }
  footer { margin-top: 18px; justify-content: space-between; flex-wrap: wrap; }
  @container (max-width: 245px) { header > .timestamp { display: none; } }
</style>
