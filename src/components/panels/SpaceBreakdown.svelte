<script lang="ts">
  import { ArrowUp, ChevronRight, FolderOpen, HardDrive, Info, RotateCcw, Sparkles } from 'lucide-svelte';
  import { api, formatApiError } from '../../lib/api';
  import { formatBytes } from '../../lib/format';
  import { kindInfo, parentPath, percentage } from '../../lib/storage';
  import { appStore } from '../../lib/stores/app.svelte';
  import { taskStore as task } from '../../lib/stores/tasks.svelte';
  import type { DiskUsageInfo, SpaceAnalysisResult } from '../../lib/types';

  let { report, disk, scan, viewDrive, hasDrive }: {
    report: SpaceAnalysisResult;
    disk: DiskUsageInfo;
    scan: (path: string) => void;
    viewDrive: () => void;
    hasDrive: boolean;
  } = $props();
  const en = $derived(appStore.settings.language === 'en-US');
  const t = (zh: string, english: string) => en ? english : zh;
  const parent = $derived(parentPath(report.root));
  const partial = $derived(report.cancelled || report.truncated);
  const first = $derived(report.categories[0]);
  const rows = $derived(task.spaceView === 'dirs' ? report.directories : report.largestFiles);
  const gap = $derived(disk.usedBytes - report.totalScannedBytes);
  const tabs = $derived([
    ['summary', t('按用途', 'Categories')], ['dirs', t('按目录', 'Folders')], ['files', t('大文件', 'Large files')],
  ] as const);

  async function reveal(path: string) {
    try { await api.revealInExplorer(path); }
    catch (err) { appStore.pushToast('warn', formatApiError(err)); }
  }
</script>

{#snippet openPath(path: string)}
  <button class="icon" onclick={() => reveal(path)} aria-label={t(`定位 ${path}`, `Reveal ${path}`)} title={t('在资源管理器中定位', 'Show in Explorer')}><FolderOpen size={16} /></button>
{/snippet}

<section class="card wd-glass-card">
  <div class="line between">
    <div class="min-w-0 flex-1">
      <div class="line"><h3 class="truncate max-w-full" title={report.root}>{report.root}</h3>
        {#if parent}
          <button class="link" onclick={() => hasDrive && !parentPath(parent) ? viewDrive() : scan(parent)}><ArrowUp size={13} />{t('上一级', 'Parent')}</button>
        {/if}
        {#if hasDrive && parent && parentPath(parent)}<button class="link" onclick={viewDrive}><HardDrive size={13}/>{t('回到整盘', 'Drive report')}</button>{/if}
      </div>
      <p class="muted mt-1">{t('已统计', 'Counted')} {formatBytes(report.totalScannedBytes)} · {report.totalFiles.toLocaleString()} {t('个文件', 'files')} · {(report.elapsedMs / 1000).toFixed(1)} s</p>
    </div>
    <div class="wd-seg switch">
      {#each tabs as [id, label]}
        <button aria-pressed={task.spaceView === id} class:wd-seg-active={task.spaceView === id} onclick={() => task.spaceView = id}>{label}</button>
      {/each}
    </div>
  </div>
  {#if partial}
    <div class="line between mt-3 text-warn" role="status">
      {report.cancelled ? t('已停止，仅展示停止前的结果。', 'Stopped. Only scanned items are shown.') : t('达到分析上限，结果不完整。可选择较小的目录继续。', 'Scan limit reached. Choose a smaller folder to complete the analysis.')}
      <button class="link" onclick={() => scan(report.root)}><RotateCcw size={14} />{t('重新分析', 'Scan again')}</button>
    </div>
  {/if}
  {#if !parent && !partial && !report.logical && gap > 0}
    <p class="muted mt-2">{t(`约 ${formatBytes(gap)} 未归类，可能包括系统保留空间、磁盘元数据和无法读取的目录。`, `About ${formatBytes(gap)} is unaccounted for, including reserved space, filesystem metadata and inaccessible folders.`)}</p>
  {/if}
  {#if report.logical || (!parent && gap < 0)}
    <p class="text-warn mt-2">{t('部分数据按文件大小估算，或分析时磁盘发生变化，合计可能与系统不同。', 'Some sizes are estimates or the disk changed during the scan. Totals may differ from Windows.')}</p>
  {/if}
  <details class="muted mt-2">
    <summary><Info size={13} />{t(`统计说明 · 无法读取或过深 ${report.skipped.toLocaleString()} 处，跳过链接或云文件 ${report.linked.toLocaleString()} 项`, `Scan details · ${report.skipped.toLocaleString()} unavailable or too deep, ${report.linked.toLocaleString()} links or cloud files skipped`)}</summary>
    <p class="mt-1">{t(`已识别并排除 ${report.hardlinks.toLocaleString()} 个重复硬链接。按路径和文件类型推测用途，每个文件只归入一类。百分比以本次已统计的大小为准。`, `Excluded ${report.hardlinks.toLocaleString()} duplicate hard links. Each file is assigned one likely use based on its path and type. Percentages refer to counted bytes.`)}</p>
  </details>
  {#if !first}
    <p class="muted py-6 text-center">{t('没有统计到占用空间的文件。', 'No allocated files were counted.')}</p>
  {:else if task.spaceView === 'summary'}
    <div class="insight">
      <b>{t('最大占用', 'Largest category')} · {kindInfo(first.category, en).label} {formatBytes(first.sizeBytes)}</b>
      <p class="muted mt-1">{t('展开分类可查看主要位置和处理建议。占用大小不等于可清理空间。', 'Expand categories for locations and advice. Usage can exceed potential savings.')}</p>
    </div>
    {#each report.categories as group, i (group.category)}
      {@const info = kindInfo(group.category, en)}
      <details class="category" open={i === 0}>
        <summary>
          <ChevronRight class="chevron" size={14} />
          <i style:background={info.color}></i>
          <b class="flex-1">{info.label}</b>
          <span class="meter"><span style:background={info.color} style:width={`${100 * group.sizeBytes / first.sizeBytes}%`}></span></span>
          <span class="share muted">{percentage(group.sizeBytes,report.totalScannedBytes)}</span>
          <b class="size">{formatBytes(group.sizeBytes)}</b>
        </summary>
        <div class="guide">
          <p>{info.guide}</p>
          {#if group.category === 'apps'}
            <button class="link" onclick={() => appStore.navigate('software', 'cleanup')}>{t('管理应用', 'Manage apps')}<ChevronRight size={12}/></button>
          {:else if group.category === 'system'}
            <button class="link" onclick={() => appStore.openNativeTool('storage_settings')}>{t('打开 Windows 存储设置', 'Windows Storage settings')}<ChevronRight size={12}/></button>
          {:else if group.category === 'trash'}
            <button class="link" onclick={() => appStore.openNativeTool('recycle_bin')}>{t('打开回收站', 'Open Recycle Bin')}<ChevronRight size={12}/></button>
          {:else if ['data','packages'].includes(group.category)}
            <button class="link" onclick={() => appStore.navigate('hardware', 'caches')}><Sparkles size={13}/>{t('查看缓存建议', 'Review caches')}</button>
          {/if}
          <p class="muted mt-2">{t('主要位置 · 仅统计该用途的文件', 'Key locations · only files in this category')}</p>
          {#each group.locations as location}
            <div class="list-row">
              <span class="wrap flex-1" title={location.path}>{location.path}</span>
              <span>{formatBytes(location.sizeBytes)}</span>
              {#if location.path !== report.root}<button class="link" onclick={() => scan(location.path)}>{t('分析', 'Scan')}</button>{/if}
              {@render openPath(location.path)}
            </div>
          {/each}
        </div>
      </details>
    {/each}
  {:else}
    <p class="muted my-3">{task.spaceView === 'dirs' ? t('按占用列出最大的 50 项。点击文件夹继续分析。', 'Up to 50 largest entries. Select a folder to scan inside.') : t('仅定位最大的 40 个文件。先确认用途和备份，尤其是系统文件、虚拟磁盘和个人资料。', 'Up to 40 largest files. Check their purpose and backups, especially system files, virtual disks and personal data.')}</p>
    {#each rows as row}
      <div class="list-row entry">
        <div class="min-w-0 flex-1">
          {#if row.isDir}<button class="link wrap text-left" onclick={() => scan(row.path)}>{row.name}<ChevronRight size={12} /></button>
          {:else}<b class="wrap">{task.spaceView === 'dirs' ? t('当前目录中的文件', 'Files directly in this folder') : row.name}</b>{/if}
          <p class="muted wrap">{task.spaceView === 'dirs' ? `${row.fileCount.toLocaleString()} ${t('个文件','files')}` : row.path}</p>
          {#if task.spaceView === 'files'}<p class="muted">{kindInfo(row.category, en).guide}</p>{/if}
        </div>
        <span class="muted share">{percentage(row.sizeBytes, report.totalScannedBytes)}</span>
        <b class="size">{formatBytes(row.sizeBytes)}</b>
        {@render openPath(row.path)}
      </div>
    {/each}
  {/if}
</section>

<style>
  summary, .list-row { display: flex; align-items: center; gap: 10px; }
  summary { cursor: pointer; list-style: none; }
  .insight { padding: 13px 15px; margin-block: 14px 6px; border-radius: 12px; background: var(--accent-soft); }
  .category + .category, .entry { border-top: 1px solid var(--line-border); }
  .category summary { padding-block: 14px; }
  .category summary:hover, .category[open] summary { color: var(--accent-main); }
  .category[open] :global(.chevron) { transform: rotate(90deg); }
  i { width: 9px; height: 9px; border-radius: 50%; }
  .size { text-align: right; min-width: 72px; }
  .share { width: 54px; text-align: right; }
  .meter { width: 29%; background: var(--bg-track); border-radius: 5px; height: 6px; }
  .meter span { display: block; height: 100%; min-width: 2px; border-radius: inherit; }
  .guide { padding: 0 0 12px 42px; line-height: 1.65; }
  .list-row { font-size: 12.5px; border-bottom: 1px solid var(--line-border); padding: 3px 0; }
  .list-row:last-child, .entry { border-bottom: none; }
  .entry { padding: 13px 0; }
  @container (max-width: 610px) { .meter { display: none; } .guide { padding-left: 10px; } .entry .share { display: none; } }
</style>
