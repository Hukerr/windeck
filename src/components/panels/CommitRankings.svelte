<script lang="ts">
  import { ChevronDown, ChevronRight, TrendingUp } from 'lucide-svelte';
  import { api, formatApiError } from '../../lib/api';
  import { formatCommit, formatDelta } from '../../lib/format';
  import { appStore } from '../../lib/stores/app.svelte';
  import type { CommitSnapshot, CommitUsage } from '../../lib/types';

  let { sample, live = false, members = null }: {
    sample: CommitSnapshot;
    live?: boolean;
    members?: CommitUsage[] | null;
  } = $props();

  let group = $state(true);
  let expanded = $state('');
  let rows = $state.raw<CommitUsage[]>([]);
  let pending = $state(false);
  let en = $derived(appStore.settings.language === 'en-US');
  let time = $derived(new Date(sample.reading.tsMs).toLocaleString(appStore.settings.language, { hour12: false }));

  // Only request the full group when it is expanded. Historical snapshots store the ranked rows only.
  $effect(() => {
    const name = expanded;
    const ts = sample.reading.tsMs;
    if (!group || !name || !ts) return;
    let stale = false;
    if (live) {
      pending = true;
      void api.getCommitMembers(name).then((result) => {
        if (!stale) rows = result;
      }).catch((e) => {
        if (!stale) {
          rows = [];
          appStore.pushToast('warn', formatApiError(e));
        }
      }).finally(() => { if (!stale) pending = false; });
    } else {
      pending = false;
      rows = (members ?? sample.processes).filter((p) => p.name.toLowerCase() === name.toLowerCase());
    }
    return () => { stale = true; };
  });

  function started(fileTime: string | null) {
    if (!fileTime) return '—';
    return new Date(Math.trunc(Number(fileTime) / 10000) - 11644473600000).toLocaleString(appStore.settings.language, { hour12: false });
  }
</script>

{#snippet amounts(p: CommitUsage)}
  <td class="font-medium text-ink">{formatCommit(p.bytes)}</td>
  <td>{formatDelta(p.delta5)}</td>
  <td>{formatDelta(p.delta30)}</td>
  <td>
    {#if p.growing}
      <span class="text-warn">{en ? 'Sustained rise' : '持续增长'}</span>
    {:else if p.delta5 == null && p.delta30 == null}
      <span class="text-ink-subtle">—</span>
    {:else}
      <span class="text-ink-subtle">{en ? 'No flag' : '未见持续增长'}</span>
    {/if}
  </td>
{/snippet}

<div class="space-y-2" data-no-i18n>
  <div class="flex flex-wrap items-center justify-between gap-2">
    <div class="inline-flex rounded-lg border border-border bg-surface p-0.5">
      {#each [true, false] as grouped}
        <button type="button" aria-pressed={group === grouped} onclick={() => { group = grouped; expanded = ''; }}
          class="rounded-md px-2.5 py-1 text-[11.5px] {group === grouped ? 'bg-panel font-medium text-accent shadow-xs' : 'text-ink-subtle hover:text-ink'}">
          {grouped ? (en ? 'Top 6 apps' : '程序合计 · 前 6') : (en ? 'Top 12 processes' : '单个进程 · 前 12')}
        </button>
      {/each}
    </div>
    <span class="text-[11px] tabular-nums text-ink-subtle">{time} · {en ? 'Private commit' : '进程私有提交量'}</span>
  </div>
  {#if sample.lowIntegrity}
    <p class="rounded-lg bg-warn/10 px-3 py-2 text-warn">
      {en ? 'Windows limited process visibility for this low-integrity sample. The ranking and process count are incomplete.' : '采样时 WinDeck 处于低完整性级别，Windows 限制了可见进程范围。进程总数和排名均不完整。'}
    </p>
  {/if}
  {#if sample.suspects.length}
    <div class="rounded-lg border border-warn/30 bg-warn/5 px-3 py-2 text-[11.5px]">
      <div class="mb-1 flex items-center gap-1.5 font-medium text-warn">
        <TrendingUp size={14} />{en ? 'Sustained growth · investigate possible leaks' : '持续增长 · 疑似泄漏，需进一步核实'}
      </div>
      {#each sample.suspects as p}
        <div class="flex flex-wrap items-center justify-between gap-x-3 leading-5">
          <span class="break-all">{p.name} · {p.pid ? `PID ${p.pid}` : (en ? 'App total' : '同名合计')}</span>
          <span class="font-mono tabular-nums">{formatCommit(p.bytes)} · 5 min {formatDelta(p.delta5)} · 30 min {formatDelta(p.delta30)}</span>
        </div>
      {/each}
    </div>
  {/if}
  {#if sample.measured}
    <div class="overflow-x-auto rounded-lg border border-border">
      <table class="w-full whitespace-nowrap text-right text-[11.5px] tabular-nums text-ink-muted">
        <thead class="bg-surface text-ink-subtle">
          <tr>
            <th class="text-left">{group ? (en ? 'Image · count' : '程序名 · 进程数') : (en ? 'Image · PID' : '进程名 · PID')}</th>
            <th>{en ? 'Commit' : '提交量'}</th><th>{en ? '5 min Δ' : '近 5 分钟'}</th><th>{en ? '30 min Δ' : '近 30 分钟'}</th><th>{en ? 'Trend' : '趋势'}</th>
          </tr>
        </thead>
        <tbody>
          {#each group ? sample.apps : sample.processes as p}
            <tr class="border-t border-border hover:bg-surface/50">
              <td class="text-left text-ink">
                {#if group}
                  <button type="button" class="flex items-center gap-1 hover:text-accent" aria-expanded={expanded === p.name}
                    onclick={() => { rows = []; expanded = expanded === p.name ? '' : p.name; }}>
                    {#if expanded === p.name}<ChevronDown size={13} />{:else}<ChevronRight size={13} />{/if}
                    <span class="max-w-48 truncate" title={p.name}>{p.name}</span><span class="text-ink-subtle">× {p.count}</span>
                  </button>
                {:else}
                  <div class="flex gap-2"><span class="max-w-48 truncate" title={p.name}>{p.name}</span><span class="text-ink-subtle">{p.pid}</span></div>
                  <div class="text-[10.5px] text-ink-subtle">{en ? 'Started' : '启动于'} {started(p.started)}</div>
                {/if}
              </td>
              {@render amounts(p)}
            </tr>
            {#if group && expanded === p.name}
              {#each rows as proc}
                <tr class="border-t border-border bg-surface/60">
                  <td class="text-left"><div class="pl-4">PID {proc.pid} <span class="ml-1 text-[10.5px] text-ink-subtle">{started(proc.started)}</span></div></td>
                  {@render amounts(proc)}
                </tr>
              {/each}
              {#if !live && !members && rows.length < p.count}
                <tr><td colspan="5" class="text-left text-ink-subtle">{en ? 'History includes individual PIDs from the top 12 only.' : '历史快照仅保留进入前 12 名的进程明细。'}</td></tr>
              {:else if !rows.length}
                <tr><td colspan="5" class="text-center text-ink-subtle">{pending ? '…' : (en ? 'No data for this group' : '暂无该组数据')}</td></tr>
              {/if}
            {/if}
          {/each}
        </tbody>
      </table>
    </div>
    <p class="text-[11px] leading-relaxed text-ink-subtle">
      {en ? `Measured ${sample.measured} of ${sample.total} processes · ${formatCommit(sample.visible)} total. System commit also includes kernel allocations.` : `读到 ${sample.measured} / ${sample.total} 个进程的私有提交量，合计 ${formatCommit(sample.visible)}。系统提交量还包含内核等分配。`}
      {en ? 'Dashes indicate missing baselines. Group totals can grow when an app starts new processes.' : '「—」表示缺少可比样本。同名程序合计也会随新进程启动而增加。'}
    </p>
  {:else}
    <p class="text-warn">{en ? 'No private commit counters available for this sample.' : '此次采样未读到进程私有提交量。'}</p>
  {/if}
</div>

<style>
  td, th { padding: 0.45rem 0.65rem; }
  th { font-weight: 500; }
</style>
