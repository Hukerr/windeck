<script lang="ts">
  import { onMount } from 'svelte';
  import { ChartNoAxesColumn, ChevronDown, FolderOpen, HardDrive, Loader2, RefreshCw, ScanSearch, Sparkles, Square } from 'lucide-svelte';
  import { api, formatApiError } from '../../lib/api';
  import { formatBytes } from '../../lib/format';
  import { driveOf, kindInfo, parentPath } from '../../lib/storage';
  import { appStore } from '../../lib/stores/app.svelte';
  import { taskStore as task } from '../../lib/stores/tasks.svelte';
  import type { DiskUsageInfo } from '../../lib/types';
  import SpaceBreakdown from './SpaceBreakdown.svelte';
  import CacheReview from './CacheReview.svelte';

  let { section, systemOnly = false }: { section: 'space' | 'caches'; systemOnly?: boolean } = $props();
  const en = $derived(appStore.settings.language === 'en-US');
  const t = (zh: string, english: string) => en ? english : zh;
  let drives = $state<DiskUsageInfo[]>([]);
  let loading = $state(true);
  let error = $state('');
  let target = $state('');
  const disk = $derived(drives.find(d => d.drive === task.storageDrive));
  const busy = $derived(task.spaceLoading || task.cacheCleaning);
  const report = $derived(task.spaceRes && driveOf(task.spaceRes.root) === disk?.drive ? task.spaceRes : null);
  const whole = $derived(task.driveReport && driveOf(task.driveReport.root) === disk?.drive ? task.driveReport : null);
  const progress = $derived(task.spaceProgress);
  const elapsed = $derived(Math.floor((progress?.elapsedMs ?? 0) / 1000));
  const leading = $derived(progress?.categories ?? []);
  const driveRoot = $derived(disk ? disk.drive + '\\' : '');
  // Display the capacity in the same binary units as Explorer without rounding a whole drive to one decimal TB.
  const capacity = (b: number) => b >= 1024 ** 3 ? `${(b / 1024 ** 3).toLocaleString(undefined, { maximumFractionDigits: 1 })} GB` : formatBytes(b);

  async function loadDrives() {
    loading = true;
    error = '';
    try {
      drives = await api.storageDrives();
      if (!drives.some(d => d.drive === task.storageDrive)) changeDrive(drives[0]?.drive ?? '');
      target = driveOf(task.spaceScanRoot) === task.storageDrive ? task.spaceScanRoot : driveRoot;
    } catch (err) {
      error = formatApiError(err);
    } finally {
      loading = false;
    }
  }

  onMount(() => {
    if (appStore.inTauri) void loadDrives();
    else loading = false;
  });

  function changeDrive(drive: string) {
    if (task.selectStorageDrive(drive)) target = task.spaceScanRoot;
  }

  function show(next: 'space' | 'caches') {
    if (next !== section || systemOnly) appStore.navigate('hardware', next);
  }

  function scan(path: string) {
    if (busy || !path.trim()) return;
    const drive = driveOf(path);
    if (!drive || !drives.some(d => d.drive === drive)) {
      appStore.pushToast('warn', t('请选择本地磁盘上的完整文件夹路径', 'Select a full folder path on a local drive.'));
      return;
    }
    if (drive !== task.storageDrive) changeDrive(drive);
    target = path.trim().replace(/^"|"$/g, '');
    if (!parentPath(target)) task.driveReport = null;
    show('space');
    void task.runDiskSpaceScan(target);
  }

  function viewDrive() {
    if (whole) {
      task.spaceRes = whole;
      task.spaceView = 'summary';
      task.spaceError = '';
      task.spaceScanRoot = target = whole.root;
      show('space');
    } else scan(driveRoot);
  }

  async function choose() {
    try {
      const folder = await api.pickPathDialog({ pickFolder: true, title: t('选择要分析的文件夹', 'Choose a folder to analyze') });
      if (folder) scan(folder);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    }
  }
</script>

<div class="storage" data-no-i18n>
  {#if !appStore.inTauri}
    <p class="card wd-glass-card">{t('请在 WinDeck 桌面版中查看本机磁盘。', 'Open the WinDeck desktop app to view local drives.')}</p>
  {:else if !disk || error}
    <div class="card wd-glass-card line">
      {#if loading}<Loader2 class="animate-spin" size={16} />{t('读取磁盘容量…', 'Reading drive capacity…')}
      {:else}
        <span>{error || t('未找到可用的本地磁盘', 'No local drives available.')}</span>
        <button class="button" onclick={loadDrives}>{t('重新读取', 'Try again')}</button>
      {/if}
    </div>
  {:else}
    <section class="card wd-glass-card">
      <div class="line between">
        <div class="line">
          <div class="disk-select">
            <HardDrive size={17} class="text-accent" />
            <select value={disk.drive} aria-label={t('选择磁盘', 'Select drive')} disabled={busy || loading} onchange={e => changeDrive(e.currentTarget.value)}>
              {#each drives as d}<option value={d.drive}>{d.drive}</option>{/each}
            </select>
            <ChevronDown size={13} />
          </div>
          <h3>{t('可用', 'Free')} <strong>{capacity(disk.freeBytes)}</strong></h3>
        </div>
        <div class="line">
          <div class="wd-seg switch">
            <button aria-pressed={section === 'space'} class:wd-seg-active={section === 'space'} onclick={() => show('space')}><ChartNoAxesColumn size={14} />{t('空间去向', 'Usage')}</button>
            <button aria-pressed={section === 'caches' && !systemOnly} class:wd-seg-active={section === 'caches' && !systemOnly} onclick={() => show('caches')}><Sparkles size={14} />{systemOnly ? t('全部清理建议', 'All suggestions') : t('清理建议', 'Cleanup')}</button>
          </div>
          <button class="button icon" disabled={busy || loading} onclick={loadDrives} aria-label={t('刷新磁盘容量', 'Refresh drive capacity')} title={t('刷新磁盘容量', 'Refresh drive capacity')}><RefreshCw size={14} class={loading ? 'animate-spin' : ''} /></button>
        </div>
      </div>
      <div class="usage" aria-hidden="true">
        {#if whole && !whole.logical && whole.totalScannedBytes <= disk.usedBytes}
          {#each whole.categories as group}
            {@const info = kindInfo(group.category, en)}
            <span style:background={info.color} style:width={`${group.sizeBytes / disk.totalBytes * 100}%`} title={`${info.label} · ${capacity(group.sizeBytes)}`}></span>
          {/each}
          <span style:background="var(--text-subtle)" style:width={`${(disk.usedBytes - whole.totalScannedBytes) / disk.totalBytes * 100}%`} title={t('未归类', 'Not accounted for')}></span>
        {:else}
          <span style:width={`${disk.usedBytes / disk.totalBytes * 100}%`}></span>
        {/if}
      </div>
      <div class="line between muted">
        <span>{t('已用', 'Used')} {capacity(disk.usedBytes)} · {disk.usedPercent}%</span>
        <span title={t('沿用 Windows 的换算方式，1 GB 为 1024 MB', 'Windows units, 1 GB equals 1,024 MB')}>{t('总容量', 'Capacity')} {capacity(disk.totalBytes)}</span>
      </div>
      {#if task.spaceLoading}
        <div class="inset line between">
          <div class="min-w-0 flex-1">
            <div class="line"><Loader2 class="animate-spin text-accent" size={16} /><b>{t('正在分析', 'Analyzing')}</b><span class="truncate max-w-full" title={task.spaceScanRoot}>{task.spaceScanRoot}</span></div>
            <p class="muted mt-1">{t('已统计', 'Counted')} {capacity(progress?.bytes ?? 0)} · {(progress?.files ?? 0).toLocaleString()} {t('个文件', 'files')} · {(progress?.folders ?? 0).toLocaleString()} {t('个文件夹', 'folders')} · {Math.floor(elapsed / 60)}:{String(elapsed % 60).padStart(2, '0')}</p>
          </div>
          <button disabled={task.spaceStopping} class="button" onclick={() => task.stopDiskSpaceScan()}><Square size={12} />{task.spaceStopping ? t('正在停止…', 'Stopping…') : t('停止并查看', 'Stop and view')}</button>
        </div>
      {:else if section === 'space'}
        <div class="line inset">
          <button class="button primary" onclick={() => scan(driveRoot)} disabled={busy}><ScanSearch size={15} />{whole ? t('重新分析整盘', 'Rescan drive') : t('分析整盘', 'Analyze drive')}</button>
          <form class="pathbox" onsubmit={e => { e.preventDefault(); scan(target); }}>
            <input bind:value={target} disabled={busy} aria-label={t('分析路径', 'Path to analyze')} placeholder={t('或输入文件夹路径', 'Or enter a folder path')} />
            <button type="button" class="icon" disabled={busy} aria-label={t('选择文件夹', 'Choose folder')} title={t('选择文件夹', 'Choose folder')} onclick={choose}><FolderOpen size={16} /></button>
            <button class="button" disabled={busy || !target.trim()}>{t('分析路径', 'Scan path')}</button>
          </form>
        </div>
      {:else}
        <div class="line between inset">
          <div class="min-w-0 flex-1">
            {#if whole?.categories.length}
              {@const big = whole.categories[0]}
              <b>{t('占用最多', 'Largest category')} · {kindInfo(big.category, en).label} {capacity(big.sizeBytes)}</b>
              <p class="muted mt-1">{kindInfo(big.category, en).guide}</p>
            {:else}
              <b>{t('空间都去哪了？', 'What takes up space?')}</b>
              <p class="muted mt-1">{t('下方只列出已识别的项目。整盘分析还能找出大型应用、游戏、视频等占用。', 'The list below covers known locations. Analyze the drive to find large apps, games and videos.')}</p>
            {/if}
          </div>
          <button class="button" disabled={busy} onclick={viewDrive}><ScanSearch size={15}/>{whole ? t('查看整盘报告', 'Drive report') : t('只读分析整盘', 'Analyze drive')}</button>
        </div>
      {/if}
    </section>
    {#if section === 'space'}
      {#if task.spaceError}
        <div class="card wd-glass-card line between" role="alert"><span class="text-warn wrap">{task.spaceError}</span>{#if whole}<button class="button" onclick={viewDrive}>{t('回到整盘报告', 'Drive report')}</button>{/if}</div>
      {:else if report}
        {#key report}<SpaceBreakdown {report} {disk} {scan} {viewDrive} hasDrive={!!whole} />{/key}
      {:else if task.spaceLoading && progress && leading.length}
        <section class="card wd-glass-card live-usage">
          <div class="line between">
            <h3>{t('当前占用最多的类别', 'Largest categories so far')}</h3>
            <span class="muted">{t('切换页面后继续分析', 'Scan continues in the background')}</span>
          </div>
          <p class="muted">{t('只显示已扫描的部分，排名会随扫描更新。占用大小不代表可清理空间。', 'Rankings update as files are counted. Usage is not a cleanup estimate.')}</p>
          {#each leading as group (group.category)}
            {@const info = kindInfo(group.category, en)}
            <div class="live-row">
              <span class="truncate" title={info.label}>{info.label}</span>
              <span class="usage" aria-hidden="true"><span style:background={info.color} style:width={`${100 * group.sizeBytes / leading[0].sizeBytes}%`}></span></span>
              <b>{capacity(group.sizeBytes)}</b>
            </div>
          {/each}
        </section>
      {:else}
        <div class="card wd-glass-card explanation">
          <ScanSearch size={32} class="text-accent" />
          <h3>{task.spaceLoading ? t('正在按用途归类文件', 'Grouping files by use') : t('先找出占用最多的内容', 'Find what uses the most space')}</h3>
          <p class="muted">{t('分析只读取本地文件名、大小等信息。结果按用途、文件夹和大文件排列，每类都有处理建议。不会删除文件。', 'The scan reads local names and sizes only. Explore categories, folders and large files with guidance. Nothing is deleted.')}</p>
          <p class="muted">{t('整盘可能需要几分钟。跳过无权限目录、链接和云端占位文件。', 'This may take several minutes. Inaccessible folders, links and cloud placeholders are skipped.')}</p>
        </div>
      {/if}
    {:else}
      {#key disk.drive}<CacheReview {disk} {scan} {loadDrives} {systemOnly} />{/key}
    {/if}
  {/if}
</div>

<style>
  .storage { display: grid; grid-template-columns: minmax(0,1fr); gap: 16px; font-size: 13px; font-variant-numeric: tabular-nums; color: var(--text-ink); container-type: inline-size; }
  .storage :global(.card) { border-radius: 18px; padding: 20px; min-width: 0; }
  .storage :global(.line) { display: flex; align-items: center; flex-wrap: wrap; gap: 10px; }
  .storage :global(.between) { justify-content: space-between; }
  .storage :global(.muted) { color: var(--text-muted); font-size: 12.5px; line-height: 1.55; }
  .storage :global(.wrap) { overflow-wrap: anywhere; user-select: text; }
  .storage :global(h3) { font-size: 15px; font-weight: 600; }
  .storage :global(b) { font-weight: 600; }
  .storage :global(button) { display: inline-flex; gap: 6px; align-items: center; justify-content: center; font-weight: 500; cursor: pointer; }
  .storage :global(button:disabled) { opacity: .48; cursor: default; }
  .storage :global(.button) { border: 1px solid var(--line-border); border-radius: 9px; padding: 6px 12px; background: var(--bg-panel-alt); min-height: 33px; }
  .storage :global(.icon) { padding: 7px; color: var(--text-muted); }
  .storage :global(.link) { color: var(--accent-main); font-size: 12.5px; }
  .storage :global(.button:hover:enabled), .storage :global(.icon:hover:enabled) { background: var(--accent-soft); color: var(--accent-main); }
  .storage :global(.button.primary), .storage :global(.button.primary:hover:enabled) { background: var(--glass-btn-pri); color: var(--accent-ink); border-color: transparent; }
  .storage :global(.button.primary:hover:enabled) { filter: brightness(1.08); }
  .storage :global(.switch) { display: inline-flex; padding: 3px; max-width: 100%; border-radius: 11px; }
  .storage :global(.switch button) { padding: 5px 11px; color: var(--text-muted); border-radius: 8px; }
  .storage :global(.switch button[aria-pressed=true]) { color: var(--text-ink); font-weight: 600; }
  .disk-select { position: relative; display: flex; align-items: center; }
  .disk-select select { appearance: none; padding: 6px 26px 6px 34px; border: 1px solid var(--line-border); border-radius: 10px; background: var(--bg-panel-alt); font-weight: 600; font-size: 14px; cursor: pointer; }
  .disk-select option { background: var(--bg-solid); }
  .disk-select :global(svg) { position: absolute; left: 10px; pointer-events: none; }
  .disk-select :global(svg:last-child) { left: auto; right: 8px; }
  strong { font-size: 21px; letter-spacing: -.5px; margin-left: 2px; }
  .usage { background: var(--bg-track); border-radius: 10px; margin: 15px 0 7px; height: 11px; overflow: hidden; display: flex; }
  .usage span { background: var(--accent-main); }
  .live-usage p { margin: 4px 0 14px; }
  .live-row { display: grid; align-items: center; grid-template-columns: minmax(148px, 1fr) minmax(32px, 3fr) minmax(96px, auto); column-gap: 12px; min-height: 38px; }
  .live-row .usage { height: 7px; margin: 0; }
  .live-row b { text-align: right; }
  @media (prefers-reduced-motion: no-preference) {
    .live-row .usage span { transition: width 200ms ease-out; }
  }
  .inset { margin-top: 16px; padding-top: 15px; border-top: 1px solid var(--line-border); }
  .pathbox { display: flex; gap: 4px; align-items: center; min-width: min(265px,100%); flex: 1; }
  .pathbox input { min-width: 0; flex: 1; padding: 7px 10px; border-radius: 8px; background: var(--bg-panel-alt); border: 1px solid var(--line-border); }
  .explanation { text-align: center; display: grid; justify-items: center; gap: 10px; padding-block: 40px; }
  .explanation p { max-width: 34rem; }
  @container (max-width: 660px) { .storage :global(.card) { padding: 14px; } .storage :global(.line) { gap: 8px; } }
</style>
