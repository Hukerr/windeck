<script lang="ts">
  import { onMount, tick } from 'svelte';
  import {
    AlertTriangle, BrushCleaning, Check, ChevronRight, CodeXml, ExternalLink, FolderOpen,
    Globe, HardDrive, Layers, Loader2, LockKeyhole, MessageCircle, PackageMinus, RefreshCw, Search,
  } from 'lucide-svelte';
  import { api, formatApiError } from '../../lib/api';
  import { formatBytes } from '../../lib/format';
  import { appStore } from '../../lib/stores/app.svelte';
  import type { DesktopCacheGroup, InstalledAppItem } from '../../lib/types';

  let { onApps }: { onApps: (items: InstalledAppItem[]) => void } = $props();
  const en = $derived(appStore.settings.language === 'en-US');
  const t = (zh: string, english: string) => en ? english : zh;
  const labels = $derived<Record<string, string>>({
    chrome_cache: 'Google Chrome', edge_cache: 'Microsoft Edge', firefox_cache: 'Firefox', brave_cache: 'Brave',
    steam_cache: 'Steam', vscode_cache: 'Visual Studio Code', cursor_cache: 'Cursor', claude_cache: 'Claude',
    npm_cache: 'npm', pip_cache: 'Python · pip', cargo_cache: 'Rust · Cargo', wechat_logs: t('微信', 'WeChat'),
    feishu_cache: t('飞书', 'Lark'), dingtalk_cache: t('钉钉', 'DingTalk'), netease_cache: t('网易云音乐', 'NetEase Cloud Music'),
  });
  function category(id: string) {
    if (['chrome_cache', 'edge_cache', 'brave_cache', 'firefox_cache'].includes(id))
      return { icon: Globe, name: t('网页缓存', 'Web cache'), color: '#3586ed' };
    if (['npm_cache', 'pip_cache', 'cargo_cache'].includes(id))
      return { icon: CodeXml, name: t('依赖下载缓存', 'Package downloads'), color: '#a16fe3' };
    if (id === 'wechat_logs') return { icon: MessageCircle, name: t('仅运行日志', 'Logs only'), color: '#19ac80' };
    if (id === 'netease_cache') return { icon: Layers, name: t('试听缓存', 'Streaming cache'), color: '#dc627c' };
    return { icon: Layers, name: t('应用缓存', 'App cache'), color: '#129eac' };
  }

  type Operation = { type: 'clean'; groups: DesktopCacheGroup[] } | { type: 'uninstall'; app: InstalledAppItem };
  let cleanup = $state(true);
  let groups = $state.raw<DesktopCacheGroup[] | null>(null);
  let apps = $state.raw<InstalledAppItem[] | null>(null);
  let checked = $state<string[]>([]);
  let query = $state('');
  let sort = $state('size');
  let loading = $state(false);
  let running = $state(false);
  let error = $state('');
  let notice = $state('');
  let needsAttention = $state(false);
  let dialog: HTMLDialogElement;
  let pending = $state.raw<Operation | null>(null);
  const busy = $derived(loading || running);
  const selected = $derived((groups ?? []).filter(g => checked.includes(g.id)));
  const sum = (rows: DesktopCacheGroup[]) => formatBytes(rows.reduce((n, g) => n + g.sizeBytes, 0));
  const filtered = $derived.by(() => {
    const q = query.trim().toLowerCase();
    return (apps ?? []).filter(a => [a.name, a.publisher, a.version].some(s => s.toLowerCase().includes(q)))
      .sort((a, b) => (sort === 'date' ? b.installDate.localeCompare(a.installDate)
        : sort === 'size' ? (b.estimatedBytes ?? 0) - (a.estimatedBytes ?? 0) : 0)
        || a.name.localeCompare(b.name, en ? 'en' : 'zh-CN'));
  });
  function scope(a: InstalledAppItem) {
    if (!en) return a.scope;
    if (a.registrationId.startsWith('user/')) return 'Current user';
    return a.registrationId.startsWith('machine32/') ? 'System (32-bit)' : 'System (64-bit)';
  }

  async function refresh() {
    if (!appStore.inTauri || loading) return;
    loading = true;
    error = '';
    try {
      if (cleanup) {
        checked = [];
        groups = await api.scanDesktopCaches();
      } else {
        apps = await api.listInstalledApps(true);
        onApps(apps);
      }
    } catch (err) {
      if (cleanup) groups = null;
      else apps = null;
      error = formatApiError(err);
    } finally {
      loading = false;
    }
  }
  onMount(() => { void refresh(); });

  function switchTab(next: boolean) {
    if (busy || next === cleanup) return;
    cleanup = next;
    error = notice = '';
    if (!(cleanup ? groups : apps)) void refresh();
  }

  async function review(op: Operation) {
    if (busy || pending || !appStore.inTauri) return;
    pending = op;
    await tick();
    dialog?.showModal();
  }

  async function confirm() {
    const op = pending;
    if (!op || busy || !dialog.open || !appStore.inTauri) return;
    dialog.close();
    running = true;
    needsAttention = false;
    error = notice = '';
    const label = op.type === 'clean' ? t('正在清理应用缓存…', 'Cleaning app caches…')
      : t(`正在卸载 ${op.app.name}，请留意卸载窗口…`, `Uninstalling ${op.app.name}. Check for an uninstaller window…`);
    appStore.busyLabel = label;
    let failure = '';
    try {
      if (op.type === 'clean') {
        const items = op.groups.map(({ id, paths }) => ({ id, paths }));
        const result = await api.executeAction('software.desktop.clean', { items });
        const { freedBytes, skipped } = result.after as { freedBytes: number; skipped: number };
        notice = t(`清理了 ${formatBytes(freedBytes)}，跳过 ${skipped} 项`, `Cleaned ${formatBytes(freedBytes)}. Skipped ${skipped} entries.`);
      } else {
        const { registrationId, name, publisher, version } = op.app;
        const result = await api.executeAction('software.desktop.uninstall', { registrationId, name, publisher, version });
        const { installed, rebootRequired } = result.after as { installed: boolean; rebootRequired: boolean };
        needsAttention = installed || rebootRequired;
        notice = t(result.message, rebootRequired ? `Restart Windows to finish uninstalling ${name}.`
          : installed ? `${name} is still registered. Refresh to verify removal.` : `Uninstalled ${name}.`);
        groups = null;
        checked = [];
      }
      appStore.pushToast('info', notice);
    } catch (err) {
      failure = formatApiError(err);
      appStore.pushToast('error', failure);
    } finally {
      if (appStore.busyLabel === label) appStore.busyLabel = null;
      void appStore.refreshAudits();
      await refresh();
      if (failure) error = failure;
      running = false;
    }
  }
</script>

<section class="manager wd-glass-card rounded-2xl text-ink" data-qs-busy={busy || selected.length > 0 || !cleanup ? true : undefined} data-no-i18n aria-label={t('应用清理与卸载', 'App cleanup and uninstall')}>
  <header class="flex flex-wrap items-center justify-between gap-3">
    <div class="wd-seg flex rounded-xl p-1">
      <button type="button" class:wd-seg-active={cleanup} aria-pressed={cleanup} disabled={busy} onclick={() => switchTab(true)}>
        <BrushCleaning size={16} />{t('应用清理', 'App cleanup')}
      </button>
      <button type="button" class:wd-seg-active={!cleanup} aria-pressed={!cleanup} disabled={busy} onclick={() => switchTab(false)}>
        <PackageMinus size={16} />{t('应用卸载', 'Uninstall')}
      </button>
    </div>
    <button type="button" class="btn" disabled={busy || !appStore.inTauri} onclick={() => { notice = ''; void refresh(); }}>
      <RefreshCw size={14} class={loading ? 'animate-spin' : ''} />{cleanup ? t('重新扫描', 'Rescan') : t('刷新列表', 'Refresh')}
    </button>
  </header>
  {#if !appStore.inTauri}
    <p class="empty">{t('请在 Windows 桌面版中扫描缓存或管理应用。', 'Open the Windows desktop app to scan caches or manage apps.')}</p>
  {:else}
    {#if notice}<p role="status" class="flex items-center gap-2 text-ink-muted">{#if needsAttention}<AlertTriangle size={16} class="text-warn" />{:else}<Check size={16} class="text-ok" />{/if}{notice}</p>{/if}
    {#if error}<p role="alert" class="text-danger break-words">{error}</p>{/if}
    {#if !cleanup}
      <div class="flex flex-wrap items-center gap-3">
        <label class="flex flex-1 items-center gap-2 rounded-lg border border-border bg-surface px-3 py-2 text-ink-muted focus-within:border-accent">
          <Search size={15} />
          <input class="w-full min-w-32 bg-transparent text-ink outline-none" type="search" bind:value={query}
            aria-label={t('搜索应用', 'Find an app')} placeholder={t('搜索名称、发布者或版本', 'Search name, publisher or version')} />
        </label>
        <select class="rounded-lg border border-border bg-surface px-3 py-2" bind:value={sort} aria-label={t('排序', 'Sort by')}>
          <option value="size">{t('占用从大到小', 'Largest first')}</option>
          <option value="date">{t('最近安装优先', 'Recently installed')}</option>
          <option value="name">{t('应用名称', 'Name')}</option>
        </select>
        <button type="button" class="link" onclick={() => appStore.openNativeTool('installed_apps')}>
          {t('Windows 已安装的应用', 'Windows installed apps')}<ExternalLink size={13} />
        </button>
      </div>
    {/if}
    {#if busy}
      <div role="status" class="empty flex items-center justify-center gap-2"><Loader2 size={16} class="animate-spin" />
        {running ? appStore.busyLabel || t('正在刷新…', 'Refreshing…') : cleanup ? t('正在统计应用缓存…', 'Scanning caches…') : t('正在读取应用列表…', 'Reading installed apps…')}
      </div>
    {:else if cleanup && groups}
      <div class="summary wd-sub-tile flex flex-wrap items-center justify-between gap-3 rounded-xl p-4">
        <div>
          <p class="flex items-center gap-1.5 text-[12px] text-ink-muted"><HardDrive size={14} />{t(`检测到 ${groups.length} 款应用的缓存与日志`, `Cache and logs for ${groups.length} apps`)}</p>
          <div class="mt-1 text-[26px] font-semibold leading-tight tracking-tight tabular-nums">{sum(groups)}</div>
        </div>
        <div class="flex flex-wrap items-center gap-3">
          <span class="text-ink-muted">{t(`已选 ${selected.length} 项`, `${selected.length} selected`)}</span>
          <button type="button" class="btn primary" disabled={!selected.length} onclick={() => review({ type: 'clean', groups: selected })}>
            {t('预览清理', 'Review cleanup')}{#if selected.length}<span>· {sum(selected)}</span>{/if}
          </button>
        </div>
      </div>
      {#if groups.length}
        <div class="flex flex-wrap items-center justify-between gap-2 text-[12px] text-ink-muted">
          <label class="flex cursor-pointer items-center gap-2"><input type="checkbox" checked={checked.length === groups.length}
            indeterminate={!!checked.length && checked.length < groups.length}
            onchange={e => checked = e.currentTarget.checked ? (groups ?? []).map(g => g.id) : []} />{t('全选', 'Select all')}</label>
          <span>{t('只列出已识别的缓存和日志。展开可查看目录，大小为估算值。', 'Recognized caches and logs only. Expand for folders. Sizes are estimates.')}</span>
        </div>
        <div class="rows">
          {#each groups as group (group.id)}
            {@const cat = category(group.id)}
            {@const Icon = cat.icon}
            {@const name = labels[group.id] ?? group.id}
            <div class="row" class:chosen={checked.includes(group.id)}>
              <input type="checkbox" aria-label={name} value={group.id} bind:group={checked} />
              <div class="icon" style:--tint={cat.color}><Icon size={18} /></div>
              <details class="min-w-0 flex-1">
                <summary class="flex cursor-pointer items-center gap-3">
                  <span class="min-w-0 flex-1"><strong class="block truncate">{name}</strong>
                    <small>{cat.name} · {group.fileCount.toLocaleString()} {t('个文件', 'files')}</small>
                  </span>
                  <span class="meter"><span style:background={cat.color} style:width="{100 * group.sizeBytes / Math.max(groups[0].sizeBytes, 1)}%"></span></span>
                  <strong class="w-20 text-right tabular-nums">{formatBytes(group.sizeBytes)}</strong>
                  <ChevronRight size={14} />
                </summary>
                {#each group.paths as path}<code>{path}</code>{/each}
              </details>
            </div>
          {/each}
        </div>
      {:else}
        <p class="empty">{t('没有找到可清理的应用缓存或日志。', 'No supported caches or logs found.')}</p>
      {/if}
    {:else if !cleanup && apps}
      <div class="flex flex-wrap items-center justify-between gap-2 text-[12px] text-ink-muted">
        <span>{t(`桌面应用 ${filtered.length} / ${apps.length} 款 · 大小由安装程序提供`, `${filtered.length} of ${apps.length} desktop apps · Sizes reported by installers`)}</span>
        <button type="button" class="link" onclick={() => appStore.navigate('software', 'uwp')}>{t('管理预装应用', 'Preinstalled apps')}<ChevronRight size={13} /></button>
      </div>
      <div class="rows">
        {#each filtered as app (app.registrationId)}
          <div class="row">
            <div class="icon" style:--tint="var(--accent-main)"><Layers size={17} /></div>
            <div class="min-w-0 flex-1">
              <strong class="block truncate" title={app.name}>{app.name}</strong>
              <small class="block truncate" title={app.publisher}>{[app.publisher, app.version, scope(app), app.installDate.replace(/^(\d{4})(\d{2})(\d{2})$/, '$1-$2-$3')].filter(Boolean).join(' · ')}</small>
            </div>
            <span class="text-[12px] text-ink-muted tabular-nums">{app.estimatedBytes ? formatBytes(app.estimatedBytes) : '—'}</span>
            {#if app.installLocation}
              <button type="button" class="folder" title={app.installLocation} aria-label={t(`打开 ${app.name} 目录`, `Open ${app.name} folder`)}
                onclick={() => api.revealInExplorer(app.installLocation).catch(err => appStore.pushToast('error', formatApiError(err)))}><FolderOpen size={15} /></button>
            {/if}
            <div class="action">
              {#if app.uninstall === 'protected'}
                <span class="inline-flex items-center gap-1 text-[12px] text-ink-subtle"><LockKeyhole size={12} />{t('受保护', 'Protected')}</span>
              {:else if app.uninstall === 'windows'}
                <button type="button" class="btn" title={t('WinGet 不可用或无法精确匹配，请在 Windows 设置中核对', 'Check the app in Windows settings')}
                  onclick={() => appStore.openNativeTool('installed_apps')}>{t('系统设置', 'Settings')}<ExternalLink size={12} /></button>
              {:else}
                <button type="button" class="btn remove" aria-label={t(`卸载 ${app.name}`, `Uninstall ${app.name}`)} onclick={() => review({ type: 'uninstall', app })}>{t('卸载', 'Uninstall')}</button>
              {/if}
            </div>
          </div>
        {:else}<p class="empty">{t('没有匹配的桌面应用。', 'No matching desktop apps.')}</p>{/each}
      </div>
    {/if}
  {/if}
</section>

<dialog bind:this={dialog} aria-labelledby="cleanup-title" data-no-i18n onclose={() => pending = null}
  class="m-auto w-[min(500px,92vw)] rounded-2xl border border-border bg-[var(--bg-solid)] p-5 text-[13px] text-ink shadow-2xl backdrop:bg-black/45">
  {#if pending}
    <h3 id="cleanup-title" class="mb-3 flex items-center gap-2 text-[16px] font-semibold"><AlertTriangle size={18} class="text-warn" />
      {pending.type === 'clean' ? t(`确认清理约 ${sum(pending.groups)}？`, `Clean about ${sum(pending.groups)}?`) : t('确认卸载此应用？', 'Uninstall this app?')}
    </h3>
    {#if pending.type === 'clean'}
      <p>{t('请先关闭相关应用。将直接删除下列目录的内容，跳过占用文件。此操作无法撤销。', 'Close the apps first. Files in these folders will be deleted permanently. Locked files are skipped.')}</p>
      <div class="mt-3 max-h-[45vh] space-y-3 overflow-auto rounded-xl border border-border bg-surface p-3">
        {#each pending.groups as g}
          <div><strong>{labels[g.id] ?? g.id} · {formatBytes(g.sizeBytes)}</strong>
            {#each g.paths as path}<code>{path}</code>{/each}
          </div>
        {/each}
      </div>
    {:else}
      {@const app = pending.app}
      <div class="mb-3 rounded-xl border border-border bg-surface p-3 break-words">
        <strong>{app.name}</strong><div>{[app.publisher, app.version, scope(app)].filter(Boolean).join(' · ')}</div>
        {#if app.installLocation}<code>{app.installLocation}</code>{/if}
        <code>{app.registrationId}</code>
      </div>
      <p>{t('将通过 WinGet 调用卸载程序，可能需要管理员确认。卸载可能一并删除应用数据，请先备份。WinDeck 无法撤销。', 'WinGet will run the uninstaller. Administrator approval may be required. Back up app data first. WinDeck cannot undo removal.')}</p>
    {/if}
    <div class="mt-5 flex justify-end gap-2">
      <button type="button" class="btn" onclick={() => dialog.close()}>{t('取消', 'Cancel')}</button>
      <button type="button" class="btn danger" disabled={busy} onclick={confirm}>
        {pending.type === 'clean' ? t('确认清理', 'Clean files') : t('确认卸载', 'Uninstall')}
      </button>
    </div>
  {/if}
</dialog>

<style>
  .manager { padding: 18px; display: grid; gap: 14px; font-size: 13px; grid-template-columns: minmax(0, 1fr); }
  .wd-seg button, .btn, .link, .folder { display: inline-flex; align-items: center; justify-content: center; gap: 6px; font-weight: 500; }
  button:not(:disabled) { cursor: pointer; }
  button:disabled { opacity: .55; }
  .wd-seg button { border-radius: 9px; padding: 7px 13px; color: var(--text-muted); }
  .wd-seg-active { color: var(--text-ink) !important; }
  .btn { background: var(--bg-surface); border: 1px solid var(--line-border); border-radius: 9px; padding: 7px 12px; }
  .btn:hover:not(:disabled), .folder:hover, .link { color: var(--accent-main); }
  .btn.primary, .btn.danger { color: white; border-color: transparent; background: var(--accent-main); }
  .btn.danger { background: #c73949; }
  .btn.primary:hover:not(:disabled), .btn.danger:hover:not(:disabled) { color: white; filter: brightness(1.08); }
  .summary { background-image: linear-gradient(100deg, var(--accent-soft), transparent 68%); }
  .rows { border: 1px solid var(--line-border); border-radius: 12px; overflow: hidden; }
  .row { display: flex; align-items: center; gap: 12px; padding: 11px 14px; }
  .row + .row { border-top: 1px solid var(--line-border); }
  .row:hover { background: var(--bg-surface); }
  .row.chosen { background: var(--accent-soft); }
  .row:has(details[open]) { align-items: flex-start; }
  .row:has(details[open]) input { margin-top: 10px; }
  details[open] summary :global(svg) { transform: rotate(90deg); }
  .meter { width: 19%; height: 5px; border-radius: 6px; background: var(--line-border); }
  .meter span { display: block; min-width: 2px; height: 100%; border-radius: inherit; }
  .icon { color: var(--tint); background: color-mix(in srgb, var(--tint) 13%, transparent); border-radius: 10px; display: grid; place-items: center; width: 34px; height: 34px; }
  .action { min-width: 82px; text-align: right; }
  .action .btn { font-size: 12px; padding: 5px 10px; }
  .remove:hover:not(:disabled) { color: var(--status-danger); border-color: currentColor; }
  input[type=checkbox] { accent-color: var(--accent-main); width: 15px; height: 15px; cursor: pointer; }
  strong { font-weight: 600; }
  small, code { color: var(--text-muted); font-size: 11.5px; }
  code { display: block; overflow-wrap: anywhere; margin-top: 4px; user-select: text; }
  .empty { padding: 40px 0; text-align: center; color: var(--text-muted); }
  @media (max-width: 980px) { .meter, .folder { display: none; } .row { gap: 8px; } }
</style>
