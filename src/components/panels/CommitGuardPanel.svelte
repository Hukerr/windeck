<script lang="ts">
  import { onMount } from 'svelte';
  import { Activity, ChevronDown, History, ListOrdered, RefreshCw, Settings2 } from 'lucide-svelte';
  import { api, formatApiError } from '../../lib/api';
  import { formatCommit, formatDelta } from '../../lib/format';
  import { appStore } from '../../lib/stores/app.svelte';
  import type { CommitConfig, CommitSnapshot, CommitStatus, CommitUsage } from '../../lib/types';
  import CommitHistory from './CommitHistory.svelte';
  import CommitRankings from './CommitRankings.svelte';

  type View = 'rank' | 'history' | 'options';
  let en = $derived(appStore.settings.language === 'en-US');
  let levels = $derived(en ? ['Normal', 'Watch', 'Warning', 'Danger', 'Urgent'] : ['正常', '关注', '警告', '危险', '紧急']);
  let status = $state.raw<CommitStatus | null>(null);
  let config = $derived(status?.config);
  let enabled = $derived(!!config?.enabled);
  let reading = $derived(status?.current);
  let percent = $derived(reading?.limit ? reading.commit * 100 / reading.limit : null);
  let level = $derived(reading?.level ?? 0);
  let last = $state.raw<[CommitSnapshot, CommitUsage[]] | null>(null);
  let sample = $derived(enabled ? status?.latest : last?.[0]);
  let largest = $derived(sample?.processes[0]);
  let view = $state<View | null>(null);
  let incident = $state<number | null>(null);
  let draft = $state<number[]>([]);
  let notify = $state(false);
  let valid = $derived(draft.length === 4 && draft.every((n, i) => Number.isInteger(n) && n >= 1 && n <= 100 && (!i || n > draft[i - 1])));
  let saving = $state(false);
  let inspecting = $state(false);
  let error = $state('');
  let polling = false;
  let revision = 0;

  async function refresh() {
    if (polling || saving || document.hidden) return;
    polling = true;
    const token = revision;
    try {
      const data = await api.getCommitGuardStatus();
      if (token === revision) {
        status = data;
        error = '';
      }
    } catch (e) {
      if (token === revision) error = formatApiError(e);
    } finally {
      polling = false;
    }
  }

  async function update(patch: Partial<CommitConfig>) {
    if (!config || saving || (patch.thresholds && !valid)) return;
    revision++;
    saving = true;
    try {
      status = await api.saveCommitGuardConfig({ ...config, ...patch });
      last = null;
      error = '';
      if (patch.thresholds) view = null;
    } catch (e) {
      appStore.pushToast('error', formatApiError(e));
    } finally {
      saving = false;
    }
  }

  async function inspect() {
    if (enabled || inspecting || saving) return;
    inspecting = true;
    const token = revision;
    try {
      const result = await api.inspectCommitNow();
      if (token === revision) last = result;
    } catch (e) {
      appStore.pushToast('error', formatApiError(e));
    } finally {
      inspecting = false;
    }
  }

  function toggle(target: View) {
    incident = null;
    view = view === target ? null : target;
    if (view === 'options' && config) {
      draft = [...config.thresholds];
      notify = config.notify;
    }
    if (view === 'rank' && !enabled) void inspect();
    if (view !== 'rank') last = null;
  }

  onMount(() => {
    if (!appStore.inTauri) return;
    if (appStore.commitIncidentAt != null) {
      incident = appStore.commitIncidentAt;
      appStore.commitIncidentAt = null;
      view = 'history';
    }
    void refresh();
    const timer = window.setInterval(refresh, 2000);
    document.addEventListener('visibilitychange', refresh);
    return () => {
      revision++;
      window.clearInterval(timer);
      document.removeEventListener('visibilitychange', refresh);
    };
  });
</script>

{#if appStore.inTauri}
  <section class="space-y-3.5 rounded-xl border border-border bg-panel p-4 text-[12px] text-ink" data-no-i18n>
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div class="space-y-1">
        <div class="flex items-center gap-2">
          <Activity size={16} class="text-accent" />
          <h3 class="text-[14.5px] font-semibold">{en ? 'Commit guard & leak diagnosis' : '内存异常守护与泄漏诊断'}</h3>
          {#if percent != null}
            <span class="rounded-full px-2 py-0.5 text-[11px] font-medium {level >= 3 ? 'bg-danger/10 text-danger' : level === 2 ? 'bg-warn/15 text-warn' : level === 1 ? 'bg-accent/10 text-accent' : 'bg-ok/10 text-ok'}">{levels[level]}</span>
          {/if}
        </div>
        <p class="text-ink-subtle">{enabled
          ? (en ? `Recording in the tray · Process snapshots every ${level >= 3 ? 1 : level === 2 ? 3 : 15}s` : `托盘运行时也会记录 · 每 ${level >= 3 ? 1 : level === 2 ? 3 : 15} 秒保存进程快照`)
          : (en ? 'Live view only. Enable recording to review the minutes before a crash.' : '当前仅显示实时数据。开启守护后，可回看崩溃前的进程占用。')}</p>
      </div>
      <button type="button" role="switch" aria-checked={enabled} disabled={!config || saving}
        onclick={() => update({ enabled: !enabled })}
        class="inline-flex items-center gap-2.5 rounded-lg border border-border bg-surface px-3 py-1.5 font-medium hover:border-accent/50 disabled:opacity-50">
        {en ? 'Background recording' : '提交内存守护'}
        <span class="flex h-5 w-9 items-center rounded-full transition-colors {enabled ? 'bg-accent' : 'bg-border-strong'}">
          <span class="h-3.5 w-3.5 rounded-full bg-white shadow-xs transition-transform {enabled ? 'translate-x-4.5' : 'translate-x-0.5'}"></span>
        </span>
      </button>
    </div>
    {#if error || status?.error}
      <p role="alert" class="rounded-lg bg-warn/10 px-3 py-2 text-warn">{error || status?.error}</p>
    {/if}
    {#if reading && percent != null}
      <div class="grid gap-x-6 gap-y-3 rounded-lg border border-border bg-surface/60 px-3.5 py-3 tabular-nums sm:grid-cols-[minmax(15rem,1.6fr)_1fr_1fr_1fr]">
        <div>
          <div class="flex items-baseline justify-between gap-2 text-[11.5px] text-ink-subtle">
            <span>{en ? 'Committed / limit' : '系统已提交 / 当前上限'}</span>
            <strong class="text-[13px] {level >= 3 ? 'text-danger' : level === 2 ? 'text-warn' : 'text-ink'}">{percent.toFixed(2)}%</strong>
          </div>
          <div class="my-1 text-[15px] font-semibold">{formatCommit(reading.commit)} <span class="text-[12px] font-normal text-ink-muted">/ {formatCommit(reading.limit)}</span></div>
          <div class="h-1.5 overflow-hidden rounded-full bg-border">
            <div class="h-full rounded-full transition-[width] {level >= 3 ? 'bg-danger' : level === 2 ? 'bg-warn' : 'bg-accent'}" style:width="{Math.min(100, percent)}%"></div>
          </div>
        </div>
        <div><div class="text-[11.5px] text-ink-subtle">{en ? 'Remaining' : '剩余可提交'}</div>
          <div class="mt-2 text-[15px] font-semibold {level >= 3 ? 'text-danger' : ''}">{formatCommit(Math.max(0, reading.limit - reading.commit))}</div></div>
        <div><div class="text-[11.5px] text-ink-subtle">{en ? 'Peak since boot' : '本次开机峰值'}</div>
          <div class="mt-2 text-[15px] font-semibold">{formatCommit(reading.peak)}</div></div>
        <div><div class="text-[11.5px] text-ink-subtle">{en ? 'Change · 5 min' : '近 5 分钟变化'}</div>
          <div class="mt-2 text-[15px] font-semibold">{formatDelta(sample?.delta5)}</div></div>
      </div>
      {#if level >= 2}
        <p role="alert" class="rounded-lg px-3 py-2 {level >= 3 ? 'bg-danger/10 text-danger' : 'bg-warn/10 text-warn'}">
          {reading.reason === 'rapid' ? (en ? 'Commit is rising rapidly.' : '可提交额度正在快速消耗。') : (en ? 'Low commit headroom.' : '剩余可提交内存不足。')}
          {en ? 'Save your work and check the largest and fastest-growing processes.' : '请先保存工作，再查看占用大或持续增长的进程。'}
        </p>
      {/if}
    {:else if status}
      <p class="text-warn">{en ? 'System commit counters unavailable.' : '暂时无法读取系统提交内存计数器。'}</p>
    {/if}
    {#if largest || sample?.suspects.length}
      <div class="flex flex-wrap gap-x-4 gap-y-1 text-[11.5px] text-ink-subtle">
        {#if largest}
          <span class="break-all">{sample?.lowIntegrity ? (en ? 'Limited view · Largest visible process' : '可见范围受限 · 最大可见进程') : (en ? 'Largest at last sample' : '上次采样最大进程')} <strong class="font-medium text-ink">{largest.name}</strong> · PID {largest.pid} · {formatCommit(largest.bytes)}</span>
        {/if}
        {#if sample?.suspects.length}
          <button type="button" class="break-all text-warn hover:underline" onclick={() => view = 'rank'}>{en ? 'Sustained rise' : '持续增长'} · {sample.suspects[0].name} →</button>
        {/if}
      </div>
    {/if}
    <div class="flex flex-wrap items-center gap-2">
      {#each [
        { id: 'rank', icon: ListOrdered, label: enabled ? (en ? 'Process trends' : '进程排行与增长') : (en ? 'Inspect now' : '即时查看进程') },
        { id: 'history', icon: History, label: en ? 'History & CSV' : '历史快照与导出' },
        { id: 'options', icon: Settings2, label: en ? 'Alerts & thresholds' : '预警设置' },
      ] as item}
        <button type="button" class="inline-flex items-center gap-1.5 rounded-lg border px-2.5 py-1.5 disabled:opacity-50 {view === item.id ? 'border-accent/40 bg-accent/5 text-accent' : 'border-border text-ink-muted hover:border-accent/50'}"
          aria-expanded={view === item.id} disabled={saving || (!config && item.id !== 'history')} onclick={() => toggle(item.id as View)}>
          <item.icon size={14} />{item.label}<ChevronDown size={12} class={view === item.id ? 'rotate-180' : ''} />
        </button>
      {/each}
      <span class="ml-auto text-[11px] text-ink-subtle">{en ? 'No automatic process termination or page file changes' : '仅记录和预警，不结束进程、不改虚拟内存'}</span>
    </div>
    {#if view === 'history'}
      <CommitHistory {incident} onclear={() => { revision++; last = null; void refresh(); }} />
    {:else if view === 'rank'}
      <div class="space-y-2 border-t border-border pt-3">
        {#if !enabled}
          <div class="flex items-center justify-between gap-2 text-[11.5px] text-ink-subtle">
            {en ? 'One snapshot, kept off disk. Enable recording for 5 and 30 minute trends.' : '单次查看不写入硬盘。开启守护满 5 分钟、30 分钟后可查看对应变化。'}
            <button class="inline-flex shrink-0 items-center gap-1 text-accent" type="button" disabled={inspecting} onclick={inspect}><RefreshCw size={13} class={inspecting ? 'animate-spin' : ''} />{en ? 'Refresh' : '刷新'}</button>
          </div>
        {/if}
        {#if sample}
          <CommitRankings {sample} live={enabled} members={last?.[1]} />
        {:else if enabled || inspecting}
          <p class="text-ink-subtle">{en ? 'Waiting for a sample…' : '等待进程快照…'}</p>
        {/if}
      </div>
    {:else if view === 'options' && config}
      <div class="space-y-3 border-t border-border pt-3">
        <div class="flex flex-wrap items-center gap-3">
          {#each levels.slice(1) as label, i}
            <label class="flex items-center gap-1.5">{label}
              <input type="number" min="1" max="100" step="1" bind:value={draft[i]} class="w-16 rounded-md border border-border bg-surface px-2 py-1" />%
            </label>
          {/each}
          <button type="button" class="text-accent" onclick={() => draft = [75, 85, 95, 98]}>{en ? 'Defaults' : '恢复默认值'}</button>
        </div>
        <div class="flex flex-wrap items-center justify-between gap-2">
          <label class="inline-flex items-center gap-2"><input type="checkbox" class="accent-accent" bind:checked={notify} />{en ? 'Notify on warning and escalation' : '达到警告或升级时发送 Windows 通知'}</label>
          <button type="button" class="rounded-md bg-accent px-3 py-1.5 text-white disabled:opacity-40" disabled={saving || !valid} onclick={() => update({ thresholds: [...draft], notify })}>{en ? 'Save settings' : '保存设置'}</button>
        </div>
        {#if !valid}<p class="text-warn">{en ? 'Use increasing whole numbers from 1 to 100.' : '请填写 1 到 100 之间逐级递增的整数。'}</p>{/if}
        <p class="text-[11.5px] leading-relaxed text-ink-subtle">{en
          ? 'Based on the current Windows commit limit. Low headroom or rapid growth may trigger earlier warnings. Snapshots every 15s, 3s at warning and 1s at danger. Records local image names, PIDs, start times and memory counters only.'
          : '按 Windows 当前提交上限计算。剩余额度低或增长过快时可能提前预警。平时每 15 秒采样，警告时每 3 秒，危险及以上每秒一次。仅在本地记录进程名、PID、启动时间和内存指标。'}</p>
      </div>
    {/if}
  </section>
{/if}
