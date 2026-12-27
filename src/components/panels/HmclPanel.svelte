<script lang="ts">
  import { onDestroy, tick } from 'svelte';
  import HmclEnvironmentCheck from './HmclEnvironmentCheck.svelte';
  import { CheckCircle2, Download, ExternalLink, FolderOpen, Loader2, X } from 'lucide-svelte';
  import { api, type HmclFile, type HmclProgress } from '../../lib/api';
  import { formatBytes } from '../../lib/format';
  import { appStore } from '../../lib/stores/app.svelte';

  const t = (zh: string, en: string) => appStore.settings.language === 'en-US' ? en : zh;
  let dialog: HTMLDialogElement;
  let showing = $state(false);
  let busy = $state(false);
  let stopping = $state(false);
  let progress = $state<HmclProgress | null>(null);
  let saved = $state<HmclFile | null>(null);
  let problem = $state('');
  const percent = $derived(progress?.total ? Math.min(100, Math.floor(progress.bytes / progress.total * 100)) : null);

  function explain(code: string) {
    switch (code) {
      case 'busy': return t('另一个下载正在进行，请稍后再试。', 'A download is already in progress. Try again shortly.');
      case 'release': return t('无法确认稳定版的来源或校验值，请查看项目官网。', 'Could not verify the stable release information. Visit the project website.');
      case 'integrity': return t('文件未通过校验，已停止保存。请重试。', 'The file failed verification and was not saved. Try again.');
      case 'save': return t('无法安全写入“下载”文件夹。请检查可用空间和权限，或前往官网下载。', 'Could not save safely to Downloads. Check disk space and permissions, or use the website.');
      case 'site': return t('无法打开浏览器。官网地址为 hmcl.huangyuhui.net/download/。', 'Could not open your browser. Visit hmcl.huangyuhui.net/download/.');
      case 'folder': return t('找不到文件，请检查下载目录或重新下载。', 'Could not locate the file. Check Downloads or download again.');
      case 'stop': return t('暂时无法取消，请稍后重试。', 'Could not cancel yet. Try again shortly.');
      default: return t('未能从 HMCL 官方服务器下载。请检查网络或前往官网。', 'Could not reach the HMCL download service. Check your connection or try the website.');
    }
  }

  function openPanel() {
    if (!busy) {
      saved = null;
      problem = '';
    }
    showing = true;
    dialog.showModal();
    dialog.scrollTop = 0;
  }

  // Keep feedback above the sticky buttons even if the runtime table is open.
  async function showFeedback() {
    await tick();
    if (dialog?.open) dialog.scrollTop = dialog.scrollHeight;
  }

  async function download() {
    if (busy || !appStore.inTauri) return;
    busy = true;
    problem = '';
    progress = null;
    saved = null;
    void showFeedback();
    try {
      saved = await api.downloadHmcl(value => { progress = value; });
    } catch (error) {
      if (error !== 'cancelled') problem = String(error);
    } finally {
      busy = false;
      stopping = false;
      void showFeedback();
    }
  }

  async function cancel() {
    if (!busy || stopping) return;
    stopping = true;
    try {
      await api.cancelHmcl();
    } catch {
      stopping = false;
      if (busy) problem = 'stop';
    }
  }

  async function reveal() {
    if (!saved) return;
    try {
      await api.revealInExplorer(saved.path);
    } catch {
      saved = null;
      problem = 'folder';
    }
  }

  onDestroy(() => { void cancel(); });
</script>

<div class="corner" data-no-i18n>
  <button type="button" class="cube" aria-haspopup="dialog" aria-label={t('方块角落 · HMCL', 'Block corner · HMCL')}
    title={t('方块角落', 'Block corner')} onclick={openPanel}>
    <svg width="19" height="20" viewBox="0 0 20 22" aria-hidden="true">
      <path fill="currentColor" d="M10 1 19 6 10 11 1 6Z" />
      <path fill="currentColor" opacity=".78" d="M1 7.5 9.3 12v9L1 16.4Z" />
      <path fill="currentColor" opacity=".48" d="M19 7.5 10.7 12v9L19 16.4Z" />
    </svg>
  </button>
</div>

<dialog bind:this={dialog} aria-labelledby="hmcl-title" aria-describedby="hmcl-info" data-no-i18n
  onclose={() => { if (!dialog.open) { showing = false; void cancel(); } }} onkeydown={e => e.stopPropagation()} onclick={e => { if (e.target === dialog) dialog.close(); }}>
  <div>
    <header>
      <svg class="sky" viewBox="0 0 240 68" preserveAspectRatio="none" shape-rendering="crispEdges" aria-hidden="true">
        <defs>
          <linearGradient id="hmcl-dusk" x2="0" y2="1">
            <stop stop-color="#142749" /><stop offset=".57" stop-color="#367692" /><stop offset="1" stop-color="#ffc080" />
          </linearGradient>
          <linearGradient id="hmcl-shade">
            <stop stop-color="#0c1b36" /><stop offset="1" stop-color="#0e2340" stop-opacity="0" />
          </linearGradient>
        </defs>
        <path fill="url(#hmcl-dusk)" d="M0 0h240v68H0z" />
        <path fill="#fff7c9" d="M175 16h9v2h4v4h2v9h-2v4h-4v2h-9v-2h-4v-4h-2v-9h2v-4h4zM142 12h1v1h-1zM212 29h1v1h-1zM156 5h1v1h-1zM193 8h1v1h-1zM119 19h1v1h-1z" />
        <path fill="#fed0a7" opacity=".72" d="M119 32h11v-2h13v2h12v1h-36zM185 28h9v-2h8v2h4v1h-21zM156 36h23v1h-23z" />
        <path fill="#48798c" d="M0 40h83v5h21v-6h15v6h9v3h16v-6h5v-4h8v4h7v4h8v4h18v-6h8v-4h12v-4h12v-5h18v37H0z" />
        <path fill="#225463" d="M0 45h109v4h12v-7h9v-5h9v8h6v5h12v3h10v4h22v-5h17v-7h12v-4h22v27H0z" />
        <path fill="#163141" d="M0 46h95v4h17v4h18v3h13v4h26v4h17v-5h10v-5h12v-3h11v-5h21v21H0z" />
        {#each [[152, 60], [200, 54], [214, 51], [228, 46]] as tree}
          <path transform={`translate(${tree[0]} ${tree[1]})`} fill="#153344" d="M-1 2v-5h-5v-3h2v-3h2v-2h-1v-3h2v-4h2v4h2v3h-1v2h2v3h2v3H1v5z" />
        {/each}
        <path fill="#82c2a0" d="M 169 65 h 17 v 1 h -17 Z M 186 60 h 10 v 1 h -10 Z M 196 55 h 12 v 1 h -12 Z M 208 52 h 11 v 1 h -11 Z M 219 47 h 21 v 1 h -21 Z" />
        <path fill="url(#hmcl-shade)" d="M0 0h166v68H0z" />
      </svg>
      <button class="close" type="button" aria-label={busy ? t('取消下载并关闭', 'Cancel download and close') : t('关闭', 'Close')}
        onclick={() => dialog.close()}><X size={16} /></button>
      <h2 id="hmcl-title">HMCL</h2>
      <p>Hello Minecraft! Launcher</p>
    </header>
    <div class="body">
      <p id="hmcl-info" class="text-[14px] font-semibold">{t('Minecraft Java 版的第三方开源启动器', 'Open-source third-party launcher for Minecraft: Java Edition')}</p>
      <p class="mt-1.5 leading-relaxed text-ink-muted">{t('仅下载启动器，不含游戏本体。校验通过后保存到系统“下载”文件夹，不会自动运行。', 'Only the launcher is included. WinDeck verifies it and saves it to Downloads without running it. The game is sold separately.')}</p>

      {#if showing && appStore.inTauri}<HmclEnvironmentCheck />{/if}

      {#if busy}
        <div class="status" role="status">
          <div class="flex justify-between gap-2">
            <span>{stopping ? t('正在取消…', 'Cancelling…') : percent === 100 ? t('正在校验文件…', 'Verifying file…') : progress ? `HMCL ${progress.version}` : t('正在获取稳定版…', 'Looking up the stable release…')}</span>
            {#if progress?.bytes}<span class="tabular-nums">{formatBytes(progress.bytes)}{percent !== null ? ` · ${percent}%` : ''}</span>{/if}
          </div>
          <progress max="100" value={percent ?? undefined} aria-label={t('下载进度', 'Download progress')}></progress>
        </div>
      {:else if saved}
        <div class="status" role="status">
          <div class="flex items-center gap-1.5 font-semibold text-ok"><CheckCircle2 size={15} />{t('下载完成，SHA-256 校验通过', 'Downloaded and verified with SHA-256')} · {formatBytes(saved.bytes)}</div>
          <p class="mt-1 break-all text-ink-muted">{saved.path}</p>
          <details class="mt-2 text-ink-muted"><summary class="cursor-pointer">SHA-256</summary><code class="break-all select-text">{saved.sha256}</code></details>
        </div>
      {/if}
      {#if problem}<p role="alert" class="mt-3 text-danger">{explain(problem)}</p>{/if}
      <div class="actions">
        {#if appStore.inTauri}
          <button class="site" type="button" onclick={() => api.openHmclSite().catch(() => problem = 'site')}>
            {t('HMCL 官网', 'HMCL website')} <ExternalLink size={13} />
          </button>
        {:else}
          <a class="site" href="https://hmcl.huangyuhui.net/download/" target="_blank" rel="noopener noreferrer">{t('HMCL 官网', 'HMCL website')} <ExternalLink size={13} /></a>
        {/if}
        {#if busy}
          <button class="secondary" type="button" disabled={stopping} onclick={cancel}><Loader2 size={15} class="animate-spin" />{t('取消下载', 'Cancel download')}</button>
        {:else if saved}
          <button class="primary" type="button" onclick={reveal}><FolderOpen size={15} />{t('在文件夹中显示', 'Show in folder')}</button>
        {:else}
          <button class="primary" type="button" disabled={!appStore.inTauri} onclick={download}>
            <Download size={15} />{problem ? t('重新下载', 'Retry download') : t('下载 Windows 稳定版', 'Download for Windows')}
          </button>
        {/if}
      </div>
    </div>
  </div>
</dialog>

<style>
  .corner, .corner button, .actions, .actions > *, .close { display: flex; align-items: center; justify-content: center; }
  .corner { gap: 10px; }
  .corner::before, .corner::after { content: ''; width: 56px; height: 1px; background: linear-gradient(90deg, transparent, var(--line-border-strong)); }
  .corner::after { transform: rotate(180deg); }
  button, .site { cursor: pointer; }
  .cube { width: 36px; height: 36px; border-radius: 10px; color: var(--text-subtle); opacity: .58; }
  .cube:hover, .cube:focus-visible { opacity: 1; color: var(--status-ok); background: var(--bg-sub-tile); }
  dialog { margin: auto; width: min(476px, 92vw); max-height: calc(100dvh - 32px); overflow-y: auto; overscroll-behavior: contain; background: var(--bg-solid); color: var(--text-ink); border: 1px solid var(--line-border); border-radius: 20px; box-shadow: 0 24px 80px #0004; }
  dialog::backdrop { background: #07112678; backdrop-filter: blur(4px); }
  header { position: relative; isolation: isolate; color: #fff; padding: 38px 24px 30px; }
  header .sky { position: absolute; inset: 0; width: 100%; height: 100%; z-index: -1; }
  h2 { font: 750 32px/1.1 var(--font-sans); letter-spacing: .06em; }
  header p { font-size: 13px; color: #d9e8fc; margin-top: 4px; }
  .close { position: absolute; top: 12px; right: 12px; width: 28px; height: 28px; border-radius: 50%; color: #fff; background: #0c1b365e; }
  .close:hover { background: #0c1b36b0; }
  .body { padding: 20px 24px 22px; font-size: 13px; }
  .status { background: var(--bg-sub-tile); border-radius: 12px; padding: 12px; margin-top: 16px; }
  progress { display: block; margin-top: 8px; width: 100%; height: 6px; accent-color: var(--accent-main); }
  .actions { position: sticky; bottom: 0; background: var(--bg-solid); flex-wrap: wrap; gap: 12px; justify-content: space-between; margin: 6px -2px -22px; padding: 14px 2px 20px; }
  @media (max-height: 680px) {
    header { padding: 22px 24px 20px; }
    .body { padding-top: 14px; }
  }
  .actions > * { gap: 6px; font-weight: 550; }
  .site { color: var(--text-muted); }
  .site:hover { color: var(--accent-main); }
  .primary, .secondary { padding: 9px 15px; border-radius: 10px; }
  .primary { color: var(--accent-ink); background: var(--glass-btn-pri); box-shadow: var(--glass-btn-shadow); }
  .secondary { border: 1px solid var(--line-border-strong); }
  .primary:hover, .secondary:hover { opacity: .88; }
  .actions button:disabled { opacity: .55; cursor: default; }
</style>
