<script lang="ts">
  import { onMount } from 'svelte';
  import {
    AlertTriangle,
    CheckCircle2,
    ChevronDown,
    ChevronRight,
    Copy,
    FileText,
    FolderOpen,
    Loader2,
    RefreshCw,
    ShieldAlert,
  } from 'lucide-svelte';
  import { api, formatApiError } from '../../lib/api';
  import { formatBytes, formatCommit } from '../../lib/format';
  import { appStore } from '../../lib/stores/app.svelte';
  import type { CrashLogSnapshot } from '../../lib/types';

  let snap = $state<CrashLogSnapshot | null>(null);
  let loading = $state(false);
  let days = $state(30);
  let catFilter = $state<'all' | 'bsod' | 'power' | 'gpu_tdr' | 'hardware' | 'app' | 'memory'>('all');
  let expanded = $state<Record<string, boolean>>({});

  let isSimple = $derived(appStore.settings.uiMode === 'simple');

  let en = $derived(appStore.settings.language === 'en-US');
  let severe = $derived(snap && (snap.bsodCount + snap.hardwareErrCount + snap.memoryExhaustionCount > 0));
  let warning = $derived(snap && (snap.powerLossCount + snap.gpuResetCount + snap.memoryDiagnosticCount > 0 || !!snap.note));

  function reviewMemory(ts: number | null) {
    appStore.commitIncidentAt = ts;
    appStore.navigate('hardware', 'memory');
  }

  let filteredEvents = $derived.by(() => {
    const list = snap?.events ?? [];
    if (catFilter === 'all') return list;
    return list.filter((e) => e.category === catFilter);
  });

  onMount(() => {
    if (appStore.inTauri) void loadLogs();
  });

  async function loadLogs(force = false) {
    if (!appStore.inTauri) return;
    loading = true;
    try {
      snap = await api.readCrashLogs(days, force);
    } catch (err) {
      appStore.pushToast('error', `读取崩溃日志失败：${formatApiError(err)}`);
    } finally {
      loading = false;
    }
  }

  async function reveal(path: string) {
    try {
      await api.revealInExplorer(path);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    }
  }

  async function copyText(text: string, label: string) {
    try {
      await navigator.clipboard.writeText(text);
      appStore.pushToast('ok', `已复制${label}`);
    } catch {
      appStore.pushToast('warn', '复制失败');
    }
  }

  function badgeCls(cat: string): string {
    switch (cat) {
      case 'bsod':
      case 'hardware':
        return 'bg-danger/15 text-danger';
      case 'memory':
      case 'power':
      case 'gpu_tdr':
        return 'bg-warn/15 text-warn';
      default:
        return 'bg-surface text-ink-subtle ring-1 ring-border';
    }
  }
</script>

<div class="space-y-4">
  <section class="rounded-xl border border-border bg-panel p-5">
    <div class="flex flex-wrap items-start justify-between gap-3">
      <div class="space-y-1">
        <h3 class="text-[15px] font-semibold text-ink">
          {isSimple ? '内存耗尽、蓝屏与异常重启解读' : 'BSOD Minidump 与 Windows 崩溃事件日志'}
        </h3>
        <p class="text-[12px] text-ink-subtle">
          {#if isSimple}
            读取 Windows 事件和蓝屏转储文件，查看内存耗尽时的系统提交量和进程排名。
          {:else}
            聚合 `Minidump\*.dmp`、`MEMORY.DMP` 及事件日志（BugCheck 1001 / Kernel-Power 41 / Display 4101 / WHEA / Application Error 1000 / Resource-Exhaustion-Detector 2004、1003、1008）。
          {/if}
        </p>
      </div>
      <div class="flex items-center gap-2">
        <select
          bind:value={days}
          onchange={() => loadLogs()}
          disabled={loading}
          class="rounded-lg border border-border bg-surface px-2.5 py-1.5 text-[12px] text-ink outline-none focus:border-accent"
        >
          <option value={7}>最近 7 天</option>
          <option value={30}>最近 30 天</option>
          <option value={90}>最近 90 天</option>
          <option value={180}>最近 180 天</option>
        </select>
        <button
          type="button"
          onclick={() => loadLogs(true)}
          disabled={loading}
          class="inline-flex items-center gap-1.5 rounded-lg border border-border bg-surface px-3 py-1.5 text-[12px] font-medium text-ink hover:border-accent/50 disabled:opacity-50"
        >
          {#if loading}<Loader2 class="h-3.5 w-3.5 animate-spin" />{:else}<RefreshCw class="h-3.5 w-3.5" />{/if}
          <span>刷新</span>
        </button>
      </div>
    </div>

    {#if snap}
      <div class="mt-4 grid grid-cols-2 gap-2.5 sm:grid-cols-3 xl:grid-cols-6">
        <button type="button" class="rounded-lg border border-border bg-surface px-3 py-2 text-left hover:border-accent/50" onclick={() => catFilter = 'memory'}>
          <div class="text-[11px] text-ink-subtle">{en ? 'Commit exhaustion' : '提交内存耗尽'}</div>
          <div class="font-mono text-[19px] font-semibold {snap.memoryExhaustionCount > 0 ? 'text-danger' : 'text-ok'}">{snap.memoryExhaustionCount}</div>
        </button>
        <div class="rounded-lg border border-border bg-surface px-3 py-2">
          <div class="text-[11px] text-ink-subtle">蓝屏 BSOD</div>
          <div class="font-mono text-[19px] font-semibold {snap.bsodCount > 0 ? 'text-danger' : 'text-ok'}">{snap.bsodCount}</div>
        </div>
        <div class="rounded-lg border border-border bg-surface px-3 py-2">
          <div class="text-[11px] text-ink-subtle">异常断电/强关</div>
          <div class="font-mono text-[19px] font-semibold {snap.powerLossCount > 0 ? 'text-warn' : 'text-ok'}">{snap.powerLossCount}</div>
        </div>
        <div class="rounded-lg border border-border bg-surface px-3 py-2">
          <div class="text-[11px] text-ink-subtle">显卡驱动重置</div>
          <div class="font-mono text-[19px] font-semibold {snap.gpuResetCount > 0 ? 'text-warn' : 'text-ok'}">{snap.gpuResetCount}</div>
        </div>
        <div class="rounded-lg border border-border bg-surface px-3 py-2">
          <div class="text-[11px] text-ink-subtle">WHEA 硬件告警</div>
          <div class="font-mono text-[19px] font-semibold {snap.hardwareErrCount > 0 ? 'text-danger' : 'text-ok'}">{snap.hardwareErrCount}</div>
        </div>
        <div class="rounded-lg border border-border bg-surface px-3 py-2">
          <div class="text-[11px] text-ink-subtle">软件闪退</div>
          <div class="font-mono text-[19px] font-semibold text-ink">{snap.appCrashCount}</div>
        </div>
      </div>

      <div class="mt-3 flex items-center gap-2 rounded-lg border {severe ? 'border-danger/30 bg-danger/5' : warning ? 'border-warn/30 bg-warn/5' : 'border-ok/30 bg-ok/5'} px-3.5 py-2.5 text-[12.5px] text-ink">
        {#if severe}
          <ShieldAlert class="h-4 w-4 shrink-0 text-danger" />
        {:else if warning}
          <AlertTriangle class="h-4 w-4 shrink-0 text-warn" />
        {:else}
          <CheckCircle2 class="h-4 w-4 shrink-0 text-ok" />
        {/if}
        <span>{snap.summaryText}</span>
      </div>
      {#if snap.note}
        <p class="mt-2 text-[11.5px] text-warn">{snap.note}</p>
      {/if}
    {/if}
  </section>

  <!-- Minidump Files -->
  {#if snap && snap.dumpFiles.length > 0}
    <section class="rounded-xl border border-border bg-panel p-4">
      <div class="mb-2.5 flex items-center justify-between">
        <h4 class="flex items-center gap-1.5 text-[13px] font-semibold text-ink">
          <FileText class="h-4 w-4 text-accent" />
          <span>发现 {snap.dumpFiles.length} 个蓝屏转储文件 (.dmp)</span>
        </h4>
        <span class="font-mono text-[11px] text-ink-subtle">{snap.minidumpDir}</span>
      </div>
      <div class="space-y-1.5">
        {#each snap.dumpFiles as f (f.path)}
          <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border bg-surface/60 px-3 py-2 text-[12px]">
            <div class="min-w-0">
              <span class="font-mono font-medium text-ink">{f.fileName}</span>
              <span class="ml-2 text-[11px] text-ink-subtle">{f.kind} · {formatBytes(f.sizeBytes)} · {f.modifiedAt}</span>
            </div>
            <button
              type="button"
              onclick={() => reveal(f.path)}
              class="inline-flex items-center gap-1 rounded-md border border-border bg-panel px-2.5 py-1 text-[11.5px] text-ink hover:border-accent/50"
            >
              <FolderOpen class="h-3.5 w-3.5" />
              <span>定位文件</span>
            </button>
          </div>
        {/each}
      </div>
    </section>
  {/if}

  <!-- Filter pills & Events -->
  {#if snap}
    <div class="flex flex-wrap items-center gap-1.5">
      {#each [
        { id: 'all', label: `全部 (${snap.events.length})` },
        { id: 'memory', label: `${en ? 'Memory events' : '内存事件'} (${snap.events.filter((e) => e.category === 'memory').length})` },
        { id: 'bsod', label: `蓝屏 (${snap.bsodCount})` },
        { id: 'power', label: `异常断电 (${snap.powerLossCount})` },
        { id: 'gpu_tdr', label: `显卡重置 (${snap.gpuResetCount})` },
        { id: 'hardware', label: `硬件告警 (${snap.hardwareErrCount})` },
        { id: 'app', label: `软件闪退 (${snap.appCrashCount})` },
      ] as pill (pill.id)}
        <button
          type="button"
          onclick={() => (catFilter = pill.id as typeof catFilter)}
          class="rounded-full px-3 py-1 text-[11.5px] font-medium transition {catFilter === pill.id
            ? 'bg-accent text-white'
            : 'border border-border bg-panel text-ink-subtle hover:text-ink'}"
        >
          {pill.label}
        </button>
      {/each}
    </div>

    {#if filteredEvents.length === 0}
      <div class="rounded-xl border border-dashed border-border bg-panel px-4 py-10 text-center text-[12.5px] text-ink-subtle">
        当前筛选条件下没有崩溃记录。
      </div>
    {:else}
      <div class="space-y-2.5">
        {#each filteredEvents as ev (ev.id)}
          <div class="rounded-xl border border-border bg-panel p-4">
            <div class="flex flex-wrap items-start justify-between gap-2">
              <div class="min-w-0 space-y-1">
                <div class="flex flex-wrap items-center gap-2">
                  <span class="rounded-full px-2 py-0.5 text-[10.5px] font-medium {ev.memory && ev.eventId !== 1008 ? 'bg-danger/15 text-danger' : badgeCls(ev.category)}">
                    {ev.categoryLabel}
                  </span>
                  <span class="text-[13.5px] font-semibold text-ink">{ev.title}</span>
                  {#if ev.suspectedModule}
                    <span class="rounded bg-surface px-1.5 py-0.5 font-mono text-[11px] text-accent ring-1 ring-border">
                      {ev.suspectedModule}
                    </span>
                  {/if}
                </div>
                <p class="text-[12.5px] leading-relaxed text-ink-subtle">{ev.friendlyAdvice}</p>
              </div>
              <div class="flex shrink-0 items-center gap-1.5">
                <span class="font-mono text-[11px] text-ink-subtle">{ev.timestamp}</span>
                {#if ev.stopCode}
                  <button
                    type="button"
                    onclick={() => copyText(`${ev.stopCode} ${ev.stopName ?? ''}`, '停机码')}
                    class="rounded-md border border-border bg-surface p-1 text-ink-subtle hover:text-ink"
                    title="复制停机码"
                  >
                    <Copy class="h-3.5 w-3.5" />
                  </button>
                {/if}
                {#if ev.rawMessage}
                  <button
                    type="button"
                    onclick={() => (expanded[ev.id] = !expanded[ev.id])}
                    class="inline-flex items-center gap-0.5 rounded-md border border-border bg-surface px-2 py-1 text-[11px] text-ink-subtle hover:text-ink"
                  >
                    {#if expanded[ev.id]}<ChevronDown class="h-3 w-3" />{:else}<ChevronRight class="h-3 w-3" />{/if}
                    <span>原文</span>
                  </button>
                {/if}
              </div>
            </div>
            {#if ev.memory}
              {@const m = ev.memory}
              <div class="mt-3 space-y-2 rounded-lg border border-border bg-surface/60 p-3 text-[12px] tabular-nums" data-no-i18n>
                <div class="flex flex-wrap items-center justify-between gap-2">
                  <div class="flex flex-wrap gap-x-3 gap-y-1 text-ink">
                    {#if m.commit != null && m.limit}
                      <span>{en ? 'Committed' : '已提交'} <strong>{formatCommit(m.commit)} / {formatCommit(m.limit)}</strong></span>
                      <strong class="text-danger">{(m.commit * 100 / m.limit).toFixed(2)}%</strong>
                      <span>{en ? 'Remaining' : '剩余可提交'} {formatCommit(Math.max(0, m.limit - m.commit))}</span>
                    {/if}
                    <span class="text-ink-subtle">Windows · {m.ids.join(' + ')}</span>
                  </div>
                  <button type="button" class="text-accent hover:underline" onclick={() => reviewMemory(m.tsMs)}>
                    {m.tsMs ? (en ? 'Review earlier snapshots' : '查看故障前快照') : (en ? 'Open commit guard' : '打开内存守护')} →
                  </button>
                </div>
                {#if m.ids.includes(1008)}
                  <p class="text-warn">{en ? 'Windows could not complete its exhaustion diagnosis.' : 'Windows 未能完成内存耗尽诊断。'}
                    {m.errorCode != null ? '0x' + m.errorCode.toString(16).toUpperCase().padStart(8, '0') : ''}</p>
                {/if}
                {#each m.processes as p}
                  <div class="flex flex-wrap items-center justify-between gap-2 border-t border-border pt-2">
                    <span class="break-all font-medium text-ink">{p.name} · PID {p.pid}
                      {#if p.started}<span class="ml-2 text-[11px] font-normal text-ink-subtle">{en ? 'Started' : '启动于'} {p.started}</span>{/if}
                    </span>
                    <strong>{formatCommit(p.bytes)}</strong>
                  </div>
                {/each}
              </div>
            {/if}
            {#if expanded[ev.id] && ev.rawMessage}
              <pre class="mt-2.5 overflow-x-auto rounded-lg border border-border bg-surface p-2.5 font-mono text-[11px] whitespace-pre-wrap text-ink-subtle">来源: {ev.source} · EventID: {ev.eventId}
{ev.rawMessage}</pre>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
  {/if}
</div>
