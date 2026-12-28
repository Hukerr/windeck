<script lang="ts">
  import { AlertTriangle, CheckCircle2, ChevronRight, FolderOpen, Loader2, RefreshCw, ShieldCheck, Trash2 } from 'lucide-svelte';
  import { api, formatApiError } from '../../lib/api';
  import { formatBytes } from '../../lib/format';
  import { cacheGroups, cacheInfo, percentage, selectedItems, sumBytes, type CacheTier } from '../../lib/storage';
  import { appStore } from '../../lib/stores/app.svelte';
  import { taskStore as task } from '../../lib/stores/tasks.svelte';
  import type { AppCacheItem, DiskUsageInfo } from '../../lib/types';

  let { disk, scan, loadDrives, systemOnly }: { disk: DiskUsageInfo; systemOnly: boolean; scan: (path: string) => void; loadDrives: () => Promise<void> } = $props();
  const en = $derived(appStore.settings.language === 'en-US');
  const t = (zh: string, english: string) => en ? english : zh;
  let items = $state.raw<AppCacheItem[]>([]);
  let checked = $state<Record<string, boolean>>({});
  let loading = $state(true);
  let error = $state('');
  let revision = $state(0);
  let dialog: HTMLDialogElement;
  let confirmBin = $state(false);
  let result = $state<{bytes: number; skipped: number} | undefined>();
  const groups = $derived(cacheGroups(items));
  let choice = $state<CacheTier | null>(null);
  const active = $derived(choice ?? (groups.low.length ? 'low' : groups.review.length ? 'review' : 'keep'));
  const selected = $derived(selectedItems(items, checked));
  const lowBytes = $derived(sumBytes(groups.low));
  const withBin = $derived(selected.some(item => item.id === 'recycle_bin'));
  const busy = $derived(task.spaceLoading || task.cacheCleaning || loading);
  const tiers = $derived<{id: CacheTier; title: string; hint: string}[]>([
    { id: 'low', title: t('优先清理', 'Low impact'), hint: t('通常会自动重建。先退出相关软件，再选择需要清理的项目。', 'Usually rebuilt automatically. Close the apps before choosing items.') },
    { id: 'review', title: t('先看影响', 'Review first'), hint: t('逐项看影响。需要重新下载、正在使用或还有用的内容可以保留。', 'Review each trade-off. Keep data you use or will need offline.') },
    { id: 'keep', title: t('建议保留', 'Keep'), hint: t('这些内容可能包含个人资料或系统文件。这里只显示占用，不能勾选。', 'Personal or system data. These entries are for information only.') },
  ]);

  // Re-entering this page during an action must never leave an old checklist active.
  $effect(() => {
    const drive = disk.drive;
    revision;
    if (task.cacheCleaning) return;
    let current = true;
    loading = true;
    error = '';
    items = [];
    checked = {};
    choice = null;
    api.scanAppCaches(drive).then(rows => {
      if (current) items = systemOnly ? rows.filter(row => row.category === 'system' || row.category === 'readonly') : rows;
    }).catch(err => {
      if (current) error = formatApiError(err);
    }).finally(() => {
      if (current) loading = false;
    });
    return () => { current = false; };
  });

  async function reveal(path: string) {
    try { await api.revealInExplorer(path); }
    catch (err) { appStore.pushToast('warn', formatApiError(err)); }
  }

  function review() {
    if (busy || !selected.length) return;
    confirmBin = false;
    dialog.showModal();
  }

  async function clean() {
    if (!dialog.open || busy || !selected.length || (withBin && !confirmBin)) return;
    dialog.close();
    result = undefined;
    result = await task.cleanSelectedCaches(disk.drive, selected, withBin && confirmBin);
    await loadDrives();
  }
</script>

{#if result}
  <div class="card wd-glass-card line" role="status">
    <CheckCircle2 size={17} class="text-ok" />
    <b>{t(`已处理约 ${formatBytes(result.bytes)}，跳过 ${result.skipped} 项`, `Processed about ${formatBytes(result.bytes)}, skipped ${result.skipped}`)}</b>
    <span class="muted">{t('实际可用空间以上方刷新后的容量为准。', 'See the refreshed capacity above for actual free space.')}</span>
  </div>
{/if}
<section class="card wd-glass-card">
  <div class="line between">
    <h3>{systemOnly ? t('系统缓存与回收站', 'System caches & Recycle Bin') : t('清理建议', 'Cleanup suggestions')}</h3>
    <button class="link" disabled={task.cacheCleaning || loading} onclick={() => { result = undefined; revision++; }}><RefreshCw size={14} />{t('重新扫描', 'Rescan')}</button>
  </div>
  {#if task.cacheCleaning || loading}
    <p class="line muted mt-4" role="status"><Loader2 class="animate-spin" size={16}/>{task.cacheCleaning ? t('正在处理已确认的清单…', 'Processing the confirmed list…') : t('正在检查这块盘上的已知位置…', 'Checking known locations on this drive…')}</p>
  {:else if error}
    <p class="text-warn mt-3 wrap" role="alert">{error}</p>
  {:else}
    {#if !groups.low.length && !groups.review.length}
      <div class="empty">
        <b>{t('当前范围内没有检测到可清理项。', 'No cleanup candidates found in this view.')}</b>
        <p class="muted mt-1">{t('可以分析整盘，查看大型目录、下载和个人文件。', 'Analyze the drive to check large folders, downloads and personal files.')}</p>
      </div>
    {:else}
      <p class="muted mt-1">
        {#if lowBytes > 0 && disk.usedBytes >= lowBytes}
          {t(`优先项约占已用空间的 ${percentage(lowBytes, disk.usedBytes)}。`, `Low-impact items account for about ${percentage(lowBytes, disk.usedBytes)} of used space. `)}
        {:else if lowBytes === 0}
          {t('当前范围内没有可优先清理的项目。', 'No low-impact items in this view. ')}
        {/if}
        {t('默认不勾选。大小为估算值，实际释放空间可能较少。', 'Nothing is preselected. Actual savings may be lower.')}
      </p>
    {/if}
    {#if items.some(item => item.partial && !item.sizeBytes)}
      <p class="muted mt-1">{t('部分位置无法完整读取，未能估算大小的项目已略过。', 'Some locations could not be read. Entries without size estimates are omitted.')}</p>
    {/if}
    {#if groups.low.length || groups.review.length || groups.keep.length}
      <div class="tiers" role="group" aria-label={t('按清理影响查看', 'Filter by impact')}>
        {#each tiers as tier (tier.id)}
          {@const list = groups[tier.id]}
          {@const count = list.filter(item => checked[item.id]).length}
          <button class="tier" aria-pressed={active === tier.id} disabled={!list.length} onclick={() => choice = tier.id}>
            <span><i class:low={tier.id === 'low'} class:review={tier.id === 'review'}></i>{tier.title}</span>
            <span><strong>{formatBytes(sumBytes(list))}</strong>
              <small>{count ? t(`已选 ${count}/${list.length}`, `${count}/${list.length} selected`) : t(`${list.length} 项`, `${list.length} items`)}</small>
            </span>
          </button>
        {/each}
      </div>
    {/if}
    {#each tiers as tier (tier.id)}
      {@const list = groups[tier.id]}
      {#if active === tier.id && list.length}
        <div>
          <div class="line between subline">
            <p class="muted">{tier.hint}</p>
            {#if tier.id === 'low'}
              <button class="link" disabled={busy} onclick={() => checked = Object.fromEntries(list.map(item => [item.id, true]))}>{t('只选优先项', 'Select low impact only')}</button>
            {/if}
          </div>
          {#each list as item (item.id)}
            {@const info = cacheInfo(item, en)}
            <div class="row" class:chosen={checked[item.id]}>
              <div class="head">
                {#if tier.id === 'keep'}
                  <ShieldCheck size={16} class="text-ink-muted" />
                  <b>{info.name}</b>
                {:else}
                  <label><input type="checkbox" bind:checked={checked[item.id]} disabled={busy} /><b>{info.name}</b></label>
                {/if}
                {#if item.needsElevation}<span class="tag">{t('需管理员', 'Admin required')}</span>{/if}
                {#if item.partial}<span class="tag">{t('仅部分统计', 'Partial size')}</span>{/if}
                <b class="total">{formatBytes(item.sizeBytes)}</b>
              </div>
              <p class="muted">{info.hint}</p>
              {#if item.id === 'hiberfil'}
                <button class="link" onclick={() => appStore.navigate('power')}>{t('查看休眠设置', 'View hibernation settings')}<ChevronRight size={13}/></button>
              {/if}
              {#if item.id === 'recycle_bin'}
                <button class="link" onclick={() => appStore.openNativeTool('recycle_bin')}>{t('打开回收站核对文件', 'Review Recycle Bin')}<FolderOpen size={13}/></button>
              {:else}
                <details class="paths">
                  <summary><ChevronRight class="arrow" size={13}/>{t(`查看 ${item.paths.length} 个位置`, `${item.paths.length} location(s)`)} · {item.fileCount.toLocaleString()} {t('个文件', 'files')}</summary>
                  {#each item.paths as path}
                    <div class="line">
                      <span class="wrap min-w-0 flex-1">{path}</span>
                      {#if !['pagefile','hiberfil','wsl_vhdx'].includes(item.id)}<button disabled={busy} class="link" onclick={() => scan(path)}>{t('分析', 'Analyze')}</button>{/if}
                      <button class="icon" aria-label={t(`定位 ${path}`, `Reveal ${path}`)} title={t('在资源管理器中定位', 'Show in Explorer')} onclick={() => reveal(path)}><FolderOpen size={15}/></button>
                    </div>
                  {/each}
                </details>
              {/if}
            </div>
          {/each}
        </div>
      {/if}
    {/each}
  {/if}
</section>
{#if !loading && !task.cacheCleaning && selected.length}
  <div class="line between action" data-qs-busy>
    <div>
      <b>{t(`已选 ${selected.length} 项`, `${selected.length} selected`)} · {t('估算', 'Est.')} {formatBytes(sumBytes(selected))}</b>
      <button class="link ml-2" onclick={() => checked = {}}>{t('清除选择', 'Deselect')}</button>
    </div>
    <button class="button primary" disabled={busy} onclick={review}>{t('查看清理清单', 'Review selection')}<ChevronRight size={14}/></button>
  </div>
{/if}

<dialog bind:this={dialog} aria-labelledby="cache-confirm" data-no-i18n>
  <h3 id="cache-confirm" class="line"><AlertTriangle size={18} class="text-warn" />{t(`确认清理 ${disk.drive} 的 ${selected.length} 项？`, `Clean ${selected.length} items on ${disk.drive}?`)}</h3>
  <p class="mt-2">{t('先保存工作并关闭相关应用。清理会直接删除下列目录中的内容，跳过无法删除的文件，无法撤销。', 'Save your work and close relevant apps. Contents of the listed folders will be permanently deleted. Locked files are skipped.')}</p>
  {#if selected.some(item => item.partial)}<p class="text-warn mt-2">{t('有目录只统计了部分文件。清理范围仍是整个所列目录，可能超过估算。', 'Some counts are incomplete. Cleanup covers the listed folders and may exceed the estimate.')}</p>{/if}
  <div class="checklist">
    {#each selected as item}
      {@const info = cacheInfo(item, en)}
      <div>
        <b>{info.name} · {formatBytes(item.sizeBytes)}</b>
        <p class="muted">{info.hint}</p>
        {#each item.paths as path}<div class="wrap">{path}</div>{/each}
      </div>
    {/each}
  </div>
  {#if withBin}
    <label class="bin"><input type="checkbox" bind:checked={confirmBin} />{t(`我已检查，确认永久清空 ${disk.drive} 的回收站`, `I checked and want to permanently empty the Recycle Bin on ${disk.drive}`)}</label>
  {/if}
  <div class="line justify-end">
    <button class="button" onclick={() => dialog.close()}>{t('取消', 'Cancel')}</button>
    <button class="button danger" disabled={busy || !selected.length || (withBin && !confirmBin)} onclick={clean}><Trash2 size={14}/>{t('确认清理', 'Confirm cleanup')}</button>
  </div>
</dialog>

<style>
  summary, .head, label { display: flex; align-items: center; gap: 9px; }
  summary, label, input { cursor: pointer; }
  summary { list-style: none; }
  details[open] > summary :global(.arrow) { transform: rotate(90deg); }
  .empty { padding: 16px; margin-top: 12px; border-radius: 12px; background: var(--bg-panel-alt); }
  .tiers { display: grid; grid-template-columns: repeat(3,minmax(0,1fr)); gap: 10px; margin: 15px 0; }
  .tiers .tier { display: grid; justify-content: stretch; gap: 5px; padding: 12px 14px; border: 1px solid var(--line-border); border-radius: 12px; background: var(--bg-panel-alt); }
  .tier[aria-pressed=true], .tier:enabled:hover { border-color: var(--accent-main); background: var(--accent-soft); }
  .tier span { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; font-weight: 600; }
  .tier small { color: var(--text-muted); font-size: 12px; font-weight: 400; margin-left: auto; }
  .tier strong { font-size: 18px; letter-spacing: -.35px; }
  .subline { margin: 8px 0; }
  i { width: 8px; height: 8px; border-radius: 50%; background: var(--text-subtle); }
  i.low { background: #39b78a; }
  i.review { background: #e0a548; }
  @container (max-width: 600px) { .tiers { gap: 6px; } .tiers .tier { padding: 8px; } .tier strong { font-size: 15px; } }
  .total { margin-left: auto; white-space: nowrap; }
  .row { border-radius: 10px; padding: 12px; }
  .row + .row { border-top: 1px solid var(--line-border); }
  .row.chosen { background: var(--accent-soft); }
  .head { flex-wrap: wrap; font-size: 13.5px; }
  .row > p, .row > details, .row > button { margin: 4px 0 0 25px; }
  .tag { font-size: 11.5px; padding: 2px 7px; background: var(--bg-track); border-radius: 6px; color: var(--text-muted); }
  .paths { font-size: 12px; color: var(--text-muted); }
  .paths summary { width: fit-content; color: var(--accent-main); gap: 4px; }
  input { width: 16px; height: 16px; flex: none; }
  .action { position: sticky; z-index: 2; bottom: 8px; background: var(--bg-solid); border-radius: 15px; border: 1px solid var(--line-border-strong); box-shadow: 0 6px 22px #0002; padding: 12px 16px; }
  dialog { margin: auto; color: var(--text-ink); width: min(540px,92vw); padding: 20px; font-size: 13px; border-radius: 18px; background: var(--bg-solid); border: 1px solid var(--line-border); }
  dialog::backdrop { background: #0007; }
  .checklist { display: grid; grid-template-columns: minmax(0,1fr); padding: 14px; margin-block: 16px; gap: 14px; max-height: 42vh; overflow: auto; border-radius: 10px; background: var(--bg-panel-alt); }
  .checklist .wrap { font-size: 12px; margin-top: 3px; }
  .bin { margin-bottom: 14px; }
  dialog .button.danger, dialog .button.danger:enabled:hover { color: white; background: #c02f3a; }
</style>
