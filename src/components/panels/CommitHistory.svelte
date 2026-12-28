<script lang="ts">
  import { onMount } from 'svelte';
  import { Download, FolderOpen, RefreshCw, Trash2 } from 'lucide-svelte';
  import { api, formatApiError } from '../../lib/api';
  import { formatCommit, formatDelta } from '../../lib/format';
  import { appStore } from '../../lib/stores/app.svelte';
  import type { CommitSnapshot } from '../../lib/types';
  import CommitRankings from './CommitRankings.svelte';

  let { incident, onclear }: { incident: number | null; onclear: () => void } = $props();
  let en = $derived(appStore.settings.language === 'en-US');
  let eventsOnly = $state(false);
  let date = $state('');
  let pages = $state<(number | null)[]>([]);
  let index = $state(0);
  let samples = $state.raw<CommitSnapshot[]>([]);
  let selected = $derived(samples[index]);
  let confirmClear = $state(false);
  let busy = $state(false);
  let loading = $state(true);
  let exported = $state('');
  let error = $state('');
  let anchor = $state<number | null>(null);

  function timestamp(ms: number) {
    return new Date(ms).toLocaleString(appStore.settings.language, { hour12: false });
  }

  async function load(nextPages: (number | null)[], only = eventsOnly) {
    if (busy) return;
    loading = true;
    error = '';
    confirmClear = false;
    try {
      const rows = await api.getCommitHistory(nextPages.at(-1) ?? null, only);
      samples = rows;
      pages = nextPages;
      eventsOnly = only;
      index = 0;
    } catch (err) {
      error = formatApiError(err);
    } finally {
      loading = false;
    }
  }

  function reset(only: boolean, before: number | null = null) {
    anchor = before;
    date = '';
    void load([before == null ? null : before + 1], only);
  }

  async function exportCsv() {
    busy = true;
    error = '';
    exported = '';
    try {
      exported = await api.exportCommitHistory(eventsOnly);
    } catch (err) {
      error = formatApiError(err);
    } finally {
      busy = false;
    }
  }

  async function clearAll() {
    busy = true;
    try {
      await api.clearCommitHistory();
      samples = [];
      exported = '';
      onclear();
      busy = false;
      reset(false);
    } catch (err) {
      error = formatApiError(err);
    } finally {
      busy = false;
      confirmClear = false;
    }
  }

  onMount(() => reset(false, incident));
</script>

<div class="space-y-3 text-[12px]" data-no-i18n data-qs-busy={confirmClear ? true : undefined}>
  <div class="flex flex-wrap items-center justify-between gap-2">
    <div class="flex flex-wrap items-center gap-2">
      <div class="inline-flex rounded-lg border border-border bg-surface p-0.5">
        {#each [false, true] as only}
          <button type="button" disabled={busy || loading} aria-pressed={eventsOnly === only}
            class="rounded-md px-2.5 py-1 {eventsOnly === only ? 'bg-panel text-accent shadow-xs' : 'text-ink-subtle'}"
            onclick={() => reset(only)}>{only ? (en ? 'Events' : '异常快照') : (en ? 'All samples' : '全部快照')}</button>
        {/each}
      </div>
      <input type="datetime-local" step="1" aria-label={en ? 'Before local time' : '查看此时间以前的记录'} bind:value={date}
        class="min-w-0 rounded-md border border-border bg-surface px-2 py-1 text-[11px] text-ink" />
      <button type="button" disabled={busy || loading || !date || !Number.isFinite(Date.parse(date))}
        onclick={() => { anchor = Date.parse(date); void load([anchor + 1]); }} class="text-accent disabled:opacity-40">{en ? 'Before' : '查此前'}</button>
      <button type="button" class="text-ink-subtle hover:text-accent" title={en ? 'Latest' : '回到最新'} disabled={busy || loading} onclick={() => reset(eventsOnly)}><RefreshCw size={14} class={loading ? 'animate-spin' : ''} /></button>
    </div>
    <div class="flex items-center gap-3">
      <button type="button" onclick={exportCsv} disabled={busy || loading || !samples.length} class="inline-flex items-center gap-1 text-accent disabled:opacity-40">
        <Download size={14} />{eventsOnly ? (en ? 'Export all events' : '导出全部异常 CSV') : (en ? 'Export all CSV' : '导出全部 CSV')}
      </button>
      <button type="button" onclick={() => confirmClear = true} disabled={busy || loading} class="inline-flex items-center gap-1 text-ink-subtle hover:text-danger">
        <Trash2 size={13} />{en ? 'Clear history' : '清空记录'}
      </button>
    </div>
  </div>
  {#if confirmClear}
    <div class="flex flex-wrap items-center gap-3 rounded-lg bg-danger/5 p-2.5 text-danger">
      <span>{en ? 'Permanently delete all local snapshots? Exported files and Windows logs will remain.' : '确定删除所有本地内存快照？已导出的文件和 Windows 日志会保留。'}</span>
      <button type="button" disabled={busy} onclick={clearAll} class="font-medium underline">{en ? 'Delete all' : '确认删除'}</button>
      <button type="button" disabled={busy} onclick={() => confirmClear = false} class="text-ink-muted">{en ? 'Cancel' : '取消'}</button>
    </div>
  {/if}
  {#if exported}
    <button type="button" class="flex max-w-full items-center gap-1 break-all text-left text-accent hover:underline"
      onclick={() => api.revealInExplorer(exported).catch((e) => error = formatApiError(e))}><FolderOpen size={14} class="shrink-0" />{exported}</button>
  {/if}
  {#if error}<p role="alert" class="text-warn">{error}</p>{/if}
  {#if anchor != null}
    <p class="text-ink-muted">{en ? 'At or before' : '查看截至'} {timestamp(anchor)} {en ? '· Check the time of the selected sample.' : '的快照，请核对采样时间。'}</p>
  {/if}
  {#if !loading && !error && !selected}
    <p class="rounded-lg border border-dashed border-border p-4 text-center text-ink-subtle">
      {anchor != null ? (en ? 'No earlier snapshots. Recording cannot reconstruct a past incident.' : '没有此前的快照。开启守护后才能记录后续情况。') : (eventsOnly ? (en ? 'No events saved.' : '尚无异常快照。') : (en ? 'No snapshots in this range.' : '此时间范围内没有快照。'))}
    </p>
  {/if}
  {#if selected && !error}
    {@const r = selected.reading}
    <div class="grid gap-3 xl:grid-cols-[13.5rem_minmax(0,1fr)]">
      <div class="max-h-40 overflow-y-auto rounded-lg border border-border xl:max-h-[23rem]">
        {#each samples as s, i}
          <button type="button" class="flex w-full items-center justify-between gap-2 px-2.5 py-1.5 text-[11px] tabular-nums {index === i ? 'bg-accent/10 text-accent' : 'text-ink-muted hover:bg-surface'}"
            aria-pressed={i === index} onclick={() => index = i}>
            <span>{s.event ? '◆ ' : ''}{timestamp(s.reading.tsMs)}</span>
            <span class={s.reading.level >= 3 ? 'text-danger' : s.reading.level >= 2 ? 'text-warn' : ''}>{(s.reading.commit * 100 / s.reading.limit).toFixed(2)}%</span>
          </button>
        {/each}
      </div>
      <div class="min-w-0 space-y-2">
        {#if anchor && anchor - r.tsMs > 60000}
          <p class="text-warn">{en ? 'This sample predates the selected time by over one minute.' : '该快照距目标时间超过 1 分钟，可能与故障无关。'}</p>
        {/if}
        <div class="flex flex-wrap gap-x-4 gap-y-1 rounded-lg bg-surface px-3 py-2 text-[11.5px] tabular-nums">
          <strong>{en ? 'Commit' : '已提交'} {formatCommit(r.commit)} / {formatCommit(r.limit)}</strong>
          <span>{en ? 'Remaining' : '剩余'} {formatCommit(Math.max(0, r.limit - r.commit))}</span>
          <span>5 min {formatDelta(selected.delta5)} · 30 min {formatDelta(selected.delta30)}</span>
          <span>{en ? 'Paged / nonpaged' : '分页池 / 非分页池'} {formatCommit(r.paged)} / {formatCommit(r.nonPaged)}</span>
          <span>{en ? 'Free RAM' : '物理可用'} {formatCommit(r.available)}</span>
        </div>
        {#key r.tsMs}<CommitRankings sample={selected} />{/key}
      </div>
    </div>
  {/if}
  <div class="flex flex-wrap items-center justify-between gap-2 text-[11px] text-ink-subtle">
    <span>{en ? 'Up to 7 days · ◆ events up to 30 days or 200 entries · 192 MiB database cap' : '普通记录最多 7 天 · ◆ 异常最多 30 天、200 条 · 数据库上限 192 MiB'}</span>
    <div class="flex gap-3">
      <button type="button" class="text-accent disabled:opacity-40" disabled={loading || busy || pages.length <= 1} onclick={() => load(pages.slice(0, -1))}>{en ? 'Newer' : '上一页'}</button>
      <button type="button" class="text-accent disabled:opacity-40" disabled={loading || busy || samples.length < 40} onclick={() => load([...pages, samples[samples.length - 1].reading.tsMs])}>{en ? 'Older' : '下一页'}</button>
    </div>
  </div>
</div>
