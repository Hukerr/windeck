<script lang="ts">
  import {
    AlertTriangle,
    ArrowRight,
    CheckCircle2,
    Info,
    Loader2,
    Play,
    RefreshCw,
    ShieldAlert,
    Sparkles,
    Square,
    Trash2,
  } from 'lucide-svelte';
  import { formatBytes } from '../../lib/format';
  import { appStore } from '../../lib/stores/app.svelte';
  import { taskStore } from '../../lib/stores/tasks.svelte';

  let isSimple = $derived(appStore.settings.uiMode === 'simple');
  let status = $derived(taskStore.healthStatus);
  let scanning = $derived(status.running);
  let report = $derived(status.report);
  let cleaningSafe = $derived(taskStore.healthCleaningSafe);
  let displayItems = $derived(
    scanning && status.partialItems.length > 0
      ? status.partialItems
      : report?.items ?? [],
  );
  let progressPct = $derived(
    status.totalSteps > 0
      ? Math.round((status.completedSteps / status.totalSteps) * 100)
      : 0,
  );

  function fmtElapsed(ms: number): string {
    return ms < 1000 ? `${ms} ms` : `${(ms / 1000).toFixed(2)} 秒`;
  }

  function statusStyle(st: string): { card: string; badge: string } {
    switch (st) {
      case 'danger':
        return {
          card: 'border-danger/40 bg-danger/5',
          badge: 'bg-danger/15 text-danger',
        };
      case 'warn':
        return {
          card: 'border-warn/40 bg-warn/5',
          badge: 'bg-warn/15 text-warn',
        };
      case 'info':
        return {
          card: 'border-border bg-surface/60',
          badge: 'bg-accent-soft text-accent',
        };
      default:
        return {
          card: 'border-border bg-surface/40',
          badge: 'bg-ok/15 text-ok',
        };
    }
  }
</script>

<div class="space-y-4">
  <section class="wd-glass-card rounded-2xl border border-border bg-panel p-5">
    <div class="flex flex-wrap items-start justify-between gap-4">
      <div class="space-y-1">
        <div class="flex items-center gap-2">
          <Sparkles class="h-4.5 w-4.5 text-accent" />
          <h3 class="text-[15.5px] font-semibold text-ink">
            {isSimple ? '电脑一键体检（只查不乱删）' : '按需综合体检 · 原生 Win32 并发只读聚合'}
          </h3>
        </div>
        <p class="max-w-2xl text-[12.5px] text-ink-subtle">
          {#if isSimple}
            检查失效自启动、可清理缓存、旧驱动残留、硬盘健康温度、C 盘空间、近 30 天内存耗尽和蓝屏事件、系统还原点。切换页面不会中断检查，报告自动保留。
          {:else}
            纯原生 Win32/COM 后台单飞并发扫描（零 PowerShell 冷启动、切换页面/最小化托盘不中断、结果即时流式回传并预热子页缓存）。
          {/if}
        </p>
      </div>

      <div class="flex flex-wrap items-center gap-2.5">
        <label class="flex cursor-pointer items-center gap-1.5 rounded-lg border border-border bg-surface px-3 py-1.5 text-[12px] text-ink-subtle select-none">
          <input
            type="checkbox"
            bind:checked={taskStore.healthIncludeWinget}
            disabled={scanning}
            class="h-3.5 w-3.5 accent-accent"
          />
          <span>同时查 WinGet 软件更新（联网较慢）</span>
        </label>

        {#if scanning}
          <button
            type="button"
            onclick={() => void taskStore.cancelHealthCheck()}
            class="inline-flex items-center gap-1.5 rounded-lg border border-danger/35 bg-danger/10 px-3.5 py-2 text-[12.5px] font-medium text-danger transition hover:bg-danger/15 cursor-pointer"
          >
            <Square class="h-3.5 w-3.5 fill-current" />
            <span>停止</span>
          </button>
        {/if}

        <button
          type="button"
          onclick={() => void taskStore.startHealthCheck(taskStore.healthIncludeWinget)}
          disabled={scanning || !appStore.inTauri}
          class="inline-flex items-center gap-2 rounded-lg bg-accent px-4 py-2 text-[13px] font-medium text-white shadow-sm transition hover:brightness-110 disabled:opacity-60 cursor-pointer"
        >
          {#if scanning}
            <Loader2 class="h-4 w-4 animate-spin" />
            <span>体检中 {status.completedSteps}/{status.totalSteps || 6}…</span>
          {:else if report}
            <RefreshCw class="h-4 w-4" />
            <span>重新体检</span>
          {:else}
            <Play class="h-4 w-4" />
            <span>开始一键体检</span>
          {/if}
        </button>
      </div>
    </div>

    {#if scanning && status.steps.length > 0}
      <div class="mt-4 space-y-2.5 rounded-xl border border-accent/25 bg-surface/65 p-3.5">
        <div class="flex flex-wrap items-center justify-between gap-2 text-[12px]">
          <span class="font-medium text-ink">
            后台多线程并行扫描中（已完成 {status.completedSteps} / {status.totalSteps} 项 · 切页不中断）
          </span>
          <span class="font-mono text-[11.5px] text-accent">{progressPct}%</span>
        </div>
        <div class="h-1.5 w-full overflow-hidden rounded-full bg-border/60">
          <div
            class="h-full rounded-full bg-accent transition-all duration-200"
            style="width: {Math.max(8, progressPct)}%"
          ></div>
        </div>
        <div class="flex flex-wrap gap-1.5">
          {#each status.steps as step (step.id)}
            <span
              class="inline-flex items-center gap-1 rounded-full border px-2.5 py-0.5 text-[11px] {step.state === 'done'
                ? 'border-ok/30 bg-ok/10 text-ok'
                : step.state === 'error'
                  ? 'border-warn/35 bg-warn/10 text-warn'
                  : 'border-accent/25 bg-accent-soft text-accent'}"
            >
              {#if step.state === 'running'}
                <Loader2 class="h-2.5 w-2.5 animate-spin" />
              {:else if step.state === 'done'}
                <CheckCircle2 class="h-2.5 w-2.5" />
              {:else}
                <AlertTriangle class="h-2.5 w-2.5" />
              {/if}
              <span>{step.label}</span>
              {#if step.elapsedMs !== null}
                <span class="font-mono text-[10px] opacity-80">{step.elapsedMs}ms</span>
              {/if}
            </span>
          {/each}
        </div>
      </div>
    {:else if report}
      <div class="mt-4 grid grid-cols-2 gap-3 sm:grid-cols-4">
        <div class="rounded-lg border border-border bg-surface px-3.5 py-2.5">
          <div class="text-[11px] text-ink-subtle">需重点关注</div>
          <div class="mt-0.5 font-mono text-[20px] font-semibold {report.dangerCount > 0 ? 'text-danger' : 'text-ok'}">
            {report.dangerCount}
          </div>
        </div>
        <div class="rounded-lg border border-border bg-surface px-3.5 py-2.5">
          <div class="text-[11px] text-ink-subtle">建议优化</div>
          <div class="mt-0.5 font-mono text-[20px] font-semibold {report.warnCount > 0 ? 'text-warn' : 'text-ink'}">
            {report.warnCount}
          </div>
        </div>
        <div class="rounded-lg border border-border bg-surface px-3.5 py-2.5">
          <div class="text-[11px] text-ink-subtle">状态正常</div>
          <div class="mt-0.5 font-mono text-[20px] font-semibold text-ok">
            {report.okCount}
          </div>
        </div>
        <div class="rounded-lg border border-border bg-surface px-3.5 py-2.5">
          <div class="text-[11px] text-ink-subtle">累计可回收参考</div>
          <div class="mt-0.5 font-mono text-[18px] font-semibold text-accent">
            {formatBytes(report.totalReclaimableBytes)}
          </div>
        </div>
      </div>

      <div class="mt-3 flex flex-wrap items-center justify-between gap-2 text-[11.5px] text-ink-subtle">
        <div class="flex flex-wrap items-center gap-2">
          <span>扫描时间：{report.scannedAt} · 耗时 {fmtElapsed(report.elapsedMs)}</span>
          {#if status.cancelled}
            <span class="rounded-full bg-warn/15 px-2 py-0.5 text-[10.5px] text-warn">
              上次重新体检已手动停止，以下为先前报告
            </span>
          {/if}
        </div>
        {#if report.safeCacheIds.length > 0 && report.safeCacheBytes >= 1024 * 1024}
          <button
            type="button"
            onclick={() => void taskStore.cleanHealthSafeCaches()}
            disabled={cleaningSafe}
            class="inline-flex items-center gap-1.5 rounded-lg border border-accent/40 bg-accent-soft px-3 py-1.5 text-[12px] font-medium text-accent transition hover:brightness-95 disabled:opacity-60 cursor-pointer"
          >
            {#if cleaningSafe}
              <Loader2 class="h-3.5 w-3.5 animate-spin" />
              <span>正在清理安全缓存…</span>
            {:else}
              <Trash2 class="h-3.5 w-3.5" />
              <span>
                一键清理 {report.safeCacheIds.length} 项安全缓存（免弹窗 · 约 {formatBytes(report.safeCacheBytes)}）
              </span>
            {/if}
          </button>
        {/if}
      </div>
    {:else}
      <div class="mt-4 rounded-lg border border-dashed border-border bg-surface/50 px-4 py-8 text-center">
        <p class="text-[13px] font-medium text-ink">
          {status.cancelled ? '上次体检已手动停止' : '点击右上角「开始一键体检」'}
        </p>
        <p class="mt-1 text-[12px] text-ink-subtle">
          为保持开机与日常零占用，本工具绝不在后台偷偷扫盘；原生并发扫描期间可随意切换其他页面。
        </p>
      </div>
    {/if}
  </section>

  {#if displayItems.length > 0}
    <section class="space-y-2.5">
      {#if scanning}
        <div class="px-1 text-[11px] text-ink-subtle">
          已即时返回 {displayItems.length} 项结果，其余子项扫描完成后自动补齐…
        </div>
      {/if}
      {#each displayItems as item (item.id)}
        {@const st = statusStyle(item.status)}
        <div class="flex flex-wrap items-center justify-between gap-3 rounded-xl border px-4 py-3.5 {st.card}">
          <div class="flex min-w-0 flex-1 items-start gap-3">
            <div class="mt-0.5 shrink-0">
              {#if item.status === 'danger'}
                <ShieldAlert class="h-4.5 w-4.5 text-danger" />
              {:else if item.status === 'warn'}
                <AlertTriangle class="h-4.5 w-4.5 text-warn" />
              {:else if item.status === 'info'}
                <Info class="h-4.5 w-4.5 text-accent" />
              {:else}
                <CheckCircle2 class="h-4.5 w-4.5 text-ok" />
              {/if}
            </div>
            <div class="min-w-0 space-y-0.5">
              <div class="flex flex-wrap items-center gap-2">
                <span class="text-[11px] font-medium text-ink-subtle">{item.category}</span>
                <span class="text-[13.5px] font-semibold text-ink">{item.title}</span>
                <span class="rounded-full px-2 py-0.5 text-[11px] font-medium {st.badge}">
                  {item.statusLabel}
                </span>
              </div>
              <p class="text-[12.5px] text-ink">{item.summary}</p>
              {#if item.detail}
                <p class="text-[11.5px] text-ink-subtle">{item.detail}</p>
              {/if}
            </div>
          </div>

          {#if item.actionLabel && item.targetRoute}
            <button
              type="button"
              onclick={() =>
                appStore.navigate(item.targetRoute!, item.targetTab ?? undefined, item.title)
              }
              class="inline-flex shrink-0 items-center gap-1 rounded-lg border border-border bg-panel px-3 py-1.5 text-[12px] font-medium text-ink transition hover:border-accent/50 hover:text-accent cursor-pointer"
            >
              <span>{item.actionLabel}</span>
              <ArrowRight class="h-3.5 w-3.5" />
            </button>
          {/if}
        </div>
      {/each}
    </section>
  {/if}
</div>
