<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import {
    AlertTriangle,
    ChevronDown,
    ChevronRight,
    Eye,
    FlaskConical,
    HardDriveDownload,
    History,
    Play,
    RotateCcw,
    Search,
    ShieldCheck,
    X,
  } from 'lucide-svelte';
  import ModeToggle from '../components/ModeToggle.svelte';
  import CrashLogPanel from '../components/panels/CrashLogPanel.svelte';
  import { api, formatApiError } from '../lib/api';
  import { formatTimestamp, prettyJson } from '../lib/format';
  import { appStore } from '../lib/stores/app.svelte';
  import { portal } from '../lib/widgets';
  import type { ActionPreview, AuditEntry } from '../lib/types';

  let noteInput = $state('快照验证 #' + new Date().getMinutes());
  let restoreDesc = $state(`WinDeck_${new Date().toISOString().slice(0, 10)}`);
  let preview = $state<ActionPreview | null>(null);
  let moduleFilter = $state('all');
  let searchQuery = $state('');
  let expandedId = $state<string | null>(null);
  let auditTab = $state<'logs' | 'crash'>('logs');
  let pendingHighRollback = $state<AuditEntry | null>(null);
  let searchTimer: ReturnType<typeof setTimeout> | null = null;

  let isSimple = $derived(appStore.settings.uiMode === 'simple');

  $effect(() => {
    void appStore.tabRequestNonce;
    const req = appStore.consumeTabFor('audit');
    if (req === 'crash' || req === 'logs') {
      auditTab = req;
    }
  });

  const moduleLabels: Record<string, string> = {
    all: '全部功能',
    profiles: '一键场景',
    startup: '开机自启动',
    power: '电源与休眠',
    schedule: '定时开关机',
    services: '服务与任务',
    network: '网络与远程',
    display: '显示与音频',
    software: '软件与驱动',
    hardware: '磁盘、内存与清理',
    toolbox: '实用工具箱',
    system: '系统偏好 / 右键',
    security: '安全与证书拦截',
    settings: '配置备份与设置',
    audit: '备份与自检',
  };

  async function doPreview() {
    if (!appStore.inTauri) return;
    try {
      preview = await api.previewAction('audit.sandbox_note.set', { note: noteInput });
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    }
  }

  async function doApply() {
    await appStore.runSandboxNote(noteInput);
    preview = null;
  }

  async function createRestorePoint() {
    if (!appStore.inTauri) return;
    appStore.busyLabel = '正在创建 Windows 系统还原点（可能需要数十秒）…';
    try {
      const res = await api.executeAction('system.restore_point.create', {
        description: restoreDesc.trim() || 'WinDeck_Checkpoint',
      });
      await Promise.all([appStore.refreshAudits(moduleFilter, searchQuery), appStore.refreshElevation()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      await Promise.all([appStore.refreshAudits(moduleFilter, searchQuery), appStore.refreshElevation()]);
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function applyFilter() {
    if (searchTimer) {
      clearTimeout(searchTimer);
      searchTimer = null;
    }
    await appStore.refreshAudits(moduleFilter, searchQuery);
  }

  function scheduleSearchFilter() {
    if (searchTimer) clearTimeout(searchTimer);
    searchTimer = setTimeout(() => {
      searchTimer = null;
      void appStore.refreshAudits(moduleFilter, searchQuery);
    }, 220);
  }

  function requestRollback(row: AuditEntry) {
    if (row.risk === 'high') {
      pendingHighRollback = row;
      return;
    }
    void appStore.rollback(row.id, moduleFilter, searchQuery);
  }

  async function confirmHighRollback() {
    const row = pendingHighRollback;
    pendingHighRollback = null;
    if (!row) return;
    await appStore.rollback(row.id, moduleFilter, searchQuery);
  }

  onMount(() => {
    if (appStore.inTauri) {
      void appStore.refreshAudits(moduleFilter, searchQuery);
    }
  });

  onDestroy(() => {
    if (searchTimer) {
      clearTimeout(searchTimer);
      searchTimer = null;
    }
  });

  function isRowRollbackable(r: AuditEntry): boolean {
    // Keep historical entries visible, but retired Defender writes cannot be replayed.
    if (r.actionId === 'security.defender.exclusion') return false;
    return (r.status === 'success' || r.status === 'partial_failed') && !r.rolledBack && !!r.snapshotId;
  }

  function statusBadge(status: string, rolledBack: boolean): { text: string; cls: string } {
    if (status === 'failed_reverted') {
      return { text: '失败已自动还原', cls: 'bg-warn/15 text-warn' };
    }
    if (status === 'rollback_failed') {
      return { text: '回滚失败', cls: 'bg-danger/15 text-danger' };
    }
    if (rolledBack) {
      return { text: '已撤销', cls: 'bg-surface text-ink-subtle ring-1 ring-border' };
    }
    switch (status) {
      case 'success':
        return { text: '成功', cls: 'bg-ok/15 text-ok' };
      case 'partial_failed':
        return { text: '部分失败 · 可撤销', cls: 'bg-warn/15 text-warn' };
      case 'rolled_back':
        return { text: '撤销记录', cls: 'bg-accent-soft text-accent' };
      case 'noop':
        return { text: '无变化', cls: 'bg-surface text-ink-subtle ring-1 ring-border' };
      default:
        return { text: '失败', cls: 'bg-danger/15 text-danger' };
    }
  }

  let rollbackableCount = $derived(
    appStore.audits.filter((r) => isRowRollbackable(r)).length,
  );
  $effect(() => {
    appStore.visibleTab = auditTab;
    return () => { appStore.visibleTab = null; };
  });
</script>

<div class="mx-auto {isSimple ? 'max-w-5xl space-y-4' : 'max-w-6xl space-y-5'}">
  <!-- Header Banner -->
  <section class="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-panel px-5 py-4">
    <div class="space-y-0.5">
      {#if isSimple}
        <h2 class="text-[16px] font-semibold text-ink">
          后悔药中心 · 当前有 <span class="font-mono text-accent">{rollbackableCount}</span> 条记录可一键撤销
        </h2>
        <p class="text-[12.5px] text-ink-subtle">
          你在这里做的每一次重要修改都会自动留底；如果改完觉得不习惯，直接点右侧「撤销这次修改」就能恢复原样。
        </p>
      {:else}
        <h2 class="text-[15.5px] font-semibold text-ink">审计与快照回滚 · 专业模式（SQLite 事务记录）</h2>
        <p class="text-[12px] text-ink-subtle">
          包含零风险沙盒 Diff 演练、按需提权通道只读 Ping、系统还原点创建与完整 Before/After JSON 快照对比。
        </p>
      {/if}
    </div>
    <ModeToggle />
  </section>

  <!-- Sub-tabs: Logs vs Crash / BSOD -->
  <div class="flex flex-wrap items-center gap-1.5 rounded-xl border border-border bg-panel p-1.5">
    <button
      type="button"
      onclick={() => (auditTab = 'logs')}
      class="flex items-center gap-1.5 rounded-lg px-3.5 py-2 text-[13px] font-medium transition-colors cursor-pointer {auditTab === 'logs'
        ? 'bg-accent text-white shadow-xs'
        : 'text-ink-muted hover:bg-surface hover:text-ink'}"
    >
      <History size={14} />
      <span>{isSimple ? '操作记录与一键撤销' : 'SQLite 审计日志与快照回滚'}</span>
    </button>
    <button
      type="button"
      onclick={() => (auditTab = 'crash')}
      class="flex items-center gap-1.5 rounded-lg px-3.5 py-2 text-[13px] font-medium transition-colors cursor-pointer {auditTab === 'crash'
        ? 'bg-accent text-white shadow-xs'
        : 'text-ink-muted hover:bg-surface hover:text-ink'}"
    >
      <AlertTriangle size={14} />
      <span>{isSimple ? '蓝屏与崩溃解读' : 'BSOD Minidump 与崩溃日志'}</span>
    </button>
  </div>

  {#if auditTab === 'crash'}
    <CrashLogPanel />
  {:else}
  {#if isSimple}
    <!-- Simple: One-click Windows System Backup Point -->
    <section class="flex flex-wrap items-center justify-between gap-4 rounded-xl border border-border bg-panel p-5">
      <div class="flex items-start gap-3">
        <span class="flex h-10 w-10 shrink-0 items-center justify-center rounded-xl bg-accent-soft text-accent">
          <HardDriveDownload size={18} />
        </span>
        <div class="space-y-0.5">
          <h3 class="text-[14px] font-semibold text-ink">给 Windows 拍一张“系统保险快照”（还原点）</h3>
          <p class="text-[12px] text-ink-subtle">
            打算大幅改动服务、网络或系统更新前，可以先点一下备份；万一系统异常可退回此刻（不影响你的文档照片）。
          </p>
        </div>
      </div>
      <div class="flex flex-wrap items-center gap-2">
        <input
          bind:value={restoreDesc}
          type="text"
          maxlength="64"
          placeholder="给这次备份起个名字…"
          class="w-48 rounded-lg border border-border bg-surface px-3 py-1.5 text-[12.5px] text-ink outline-none focus:border-accent"
        />
        <button
          type="button"
          onclick={() => void createRestorePoint()}
          disabled={!appStore.inTauri || !!appStore.busyLabel}
          class="flex items-center gap-1.5 rounded-lg bg-accent px-3.5 py-1.5 text-[12.5px] font-medium text-accent-ink hover:opacity-90 disabled:opacity-50 cursor-pointer"
        >
          <HardDriveDownload size={14} />
          <span>立即创建还原点</span>
        </button>
      </div>
    </section>
  {:else}
    <!-- Expert: Safe Verification Drills -->
    <div class="grid grid-cols-1 gap-4 lg:grid-cols-3">
      <section class="rounded-xl border border-border bg-panel p-5 lg:col-span-2">
        <div class="flex items-center justify-between gap-2">
          <div class="flex items-center gap-2">
            <FlaskConical size={16} class="text-accent" />
            <h3 class="text-[14px] font-semibold text-ink">安全沙盒演练：预览 → 快照 → 应用 → 回滚</h3>
          </div>
          <span class="rounded bg-ok/15 px-2 py-0.5 text-[10.5px] font-medium text-ok">零系统改动</span>
        </div>
        <p class="mt-1.5 text-[12px] text-ink-subtle">
          当前沙盒值：<span class="font-medium text-ink">「{appStore.overview?.sandboxNote ?? '—'}」</span>（仅写入本地 SQLite，可放心反复测试撤销回滚）
        </p>

        <div class="mt-3 flex flex-wrap gap-2">
          <input bind:value={noteInput} type="text" maxlength="160" placeholder="输入新的测试值…" class="min-w-52 flex-1 rounded-lg border border-border bg-surface px-3 py-1.5 text-[13px] text-ink outline-none focus:border-accent" />
          <button type="button" onclick={() => void doPreview()} disabled={!appStore.inTauri || !!appStore.busyLabel} class="flex items-center gap-1.5 rounded-lg border border-border bg-panel-alt px-3 py-1.5 text-[12.5px] font-medium text-ink hover:border-border-strong disabled:opacity-50 cursor-pointer">
            <Eye size={14} /><span>预览 Diff</span>
          </button>
          <button type="button" onclick={() => void doApply()} disabled={!appStore.inTauri || !!appStore.busyLabel} class="flex items-center gap-1.5 rounded-lg bg-accent px-3.5 py-1.5 text-[12.5px] font-medium text-accent-ink hover:opacity-90 disabled:opacity-50 cursor-pointer">
            <Play size={13.5} /><span>写入快照并应用</span>
          </button>
        </div>

        {#if preview}
          <div class="mt-3 rounded-lg border border-accent/30 bg-accent-soft/50 p-3 text-[12px]">
            <div class="font-medium text-ink">预览摘要：{preview.summary}（{preview.changed ? '有变更，将自动生成快照' : '无变化，记为 noop'}）</div>
            <div class="mt-2 grid grid-cols-1 gap-2 sm:grid-cols-2 font-mono text-[11px]">
              <pre class="overflow-x-auto rounded bg-panel p-2 text-ink-muted ring-1 ring-border">Before: {JSON.stringify(preview.before)}</pre>
              <pre class="overflow-x-auto rounded bg-panel p-2 text-ink ring-1 ring-border">After:  {JSON.stringify(preview.after)}</pre>
            </div>
          </div>
        {/if}
      </section>

      <section class="flex flex-col justify-between rounded-xl border border-border bg-panel p-5">
        <div>
          <div class="flex items-center gap-2">
            <ShieldCheck size={16} class="text-accent" />
            <h3 class="text-[14px] font-semibold text-ink">按需提权通道自检</h3>
          </div>
          <p class="mt-1.5 text-[12px] text-ink-subtle leading-relaxed">
            只读调用 <code class="font-mono text-ink-muted">system.elevation.ping</code>，验证 UAC 拉起、命名管道 SDDL、PID 校验与短时授权窗复用。
          </p>
        </div>
        <div class="mt-4 space-y-2.5">
          <button type="button" onclick={() => void appStore.pingElevation()} disabled={!appStore.inTauri || !!appStore.busyLabel} class="flex w-full items-center justify-center gap-1.5 rounded-lg border border-border bg-panel-alt px-3 py-1.5 text-[12px] font-medium text-ink hover:border-accent/50 hover:bg-accent-soft disabled:opacity-50 cursor-pointer">
            <ShieldCheck size={14} class="text-accent" /><span>执行 UAC 只读 Ping</span>
          </button>
          <div class="border-t border-border pt-2.5 space-y-1.5">
            <div class="text-[11.5px] font-medium text-ink-muted">Windows 系统还原点</div>
            <div class="flex gap-1.5">
              <input bind:value={restoreDesc} type="text" maxlength="64" placeholder="还原点描述…" class="min-w-0 flex-1 rounded-md border border-border bg-surface px-2 py-1 text-[11.5px] text-ink outline-none focus:border-accent" />
              <button type="button" onclick={() => void createRestorePoint()} disabled={!appStore.inTauri || !!appStore.busyLabel} class="flex shrink-0 items-center gap-1 rounded-md border border-border bg-panel-alt px-2.5 py-1 text-[11.5px] font-medium text-ink hover:border-accent/50 disabled:opacity-50 cursor-pointer">
                <HardDriveDownload size={12.5} class="text-accent" /><span>创建</span>
              </button>
            </div>
          </div>
        </div>
      </section>
    </div>
  {/if}

  <!-- History / Audit Table -->
  <section class="rounded-xl border border-border bg-panel overflow-hidden">
    <div class="flex flex-wrap items-center justify-between gap-3 border-b border-border px-5 py-3.5">
      <div class="flex items-center gap-2">
        <History size={16} class="text-accent" />
        <div>
          <h3 class="text-[14px] font-semibold text-ink">
            {isSimple ? `最近修改记录（共 ${appStore.audits.length} 条）` : `操作审计日志（共 ${appStore.audits.length} 条）`}
          </h3>
          {#if !isSimple}
            <p class="text-[11.5px] text-ink-subtle">点击任意行可展开修改前后 JSON 快照对比</p>
          {/if}
        </div>
      </div>
      <div class="flex flex-wrap items-center gap-2">
        <select bind:value={moduleFilter} onchange={() => void applyFilter()} class="rounded-lg border border-border bg-surface px-2.5 py-1.5 text-[12.5px] text-ink outline-none">
          {#each Object.entries(moduleLabels) as [key, lbl]}
            <option value={key}>{lbl}</option>
          {/each}
        </select>
        <div class="relative">
          <Search size={13.5} class="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-ink-subtle" />
          <input
            bind:value={searchQuery}
            oninput={scheduleSearchFilter}
            type="text"
            placeholder={isSimple ? '搜索改过什么…' : '过滤标题 / Action ID…'}
            class="w-48 rounded-lg border border-border bg-surface py-1.5 pr-3 pl-8 text-[12.5px] text-ink outline-none focus:border-accent"
          />
        </div>
      </div>
    </div>

    {#if appStore.audits.length === 0}
      <div class="py-14 text-center text-[13px] text-ink-subtle">
        还没有修改记录。你在其他页面做的更改都会自动出现在这里。
      </div>
    {:else}
      <div class="divide-y divide-border">
        {#each appStore.audits as row (row.id)}
          {@const badge = statusBadge(row.status, row.rolledBack)}
          {@const isOpen = expandedId === row.id}
          {@const canRollback = isRowRollbackable(row)}
          <div class="transition-colors hover:bg-panel-alt/60">
            <div class="flex flex-wrap items-center gap-3 px-5 py-3.5">
              <button
                type="button"
                onclick={() => {
                  if (!isSimple) expandedId = isOpen ? null : row.id;
                }}
                class="flex min-w-0 flex-1 items-center gap-3 text-left {isSimple ? 'cursor-default' : 'cursor-pointer'}"
              >
                {#if !isSimple}
                  {#if isOpen}
                    <ChevronDown size={14} class="shrink-0 text-ink-subtle" />
                  {:else}
                    <ChevronRight size={14} class="shrink-0 text-ink-subtle" />
                  {/if}
                {/if}
                <span class="w-28 shrink-0 font-mono text-[11.5px] tabular-nums text-ink-subtle">
                  {formatTimestamp(row.timestamp)}
                </span>
                <span class="shrink-0 rounded-full px-2 py-0.5 text-[10.5px] font-medium {badge.cls}">
                  {badge.text}
                </span>
                {#if row.risk === 'high'}
                  <span class="shrink-0 rounded bg-danger/15 px-1.5 py-0.5 text-[10px] font-medium text-danger">
                    高风险
                  </span>
                {/if}
                {#if isSimple}
                  <span class="hidden shrink-0 rounded bg-surface px-1.5 py-0.5 text-[10.5px] text-ink-subtle ring-1 ring-border sm:inline">
                    {moduleLabels[row.module] ?? row.module}
                  </span>
                {:else if row.elevated}
                  <span class="shrink-0 rounded bg-warn/15 px-1.5 py-0.5 text-[10px] font-medium text-warn">
                    UAC
                  </span>
                {/if}
                <div class="min-w-0 flex-1">
                  <div class="truncate text-[13px] font-medium text-ink">{row.title}</div>
                  <div class="truncate text-[12px] text-ink-subtle">{row.summary}</div>
                  {#if row.errorMessage}
                    <div class="mt-1 break-words rounded bg-danger/10 px-2 py-0.5 text-[11.5px] text-danger">
                      {row.errorMessage}
                    </div>
                  {/if}
                </div>
              </button>

              {#if canRollback}
                <button
                  type="button"
                  onclick={() => requestRollback(row)}
                  disabled={!!appStore.busyLabel}
                  class="flex shrink-0 items-center gap-1 rounded-lg border px-3 py-1.5 text-[12px] font-medium disabled:opacity-50 cursor-pointer {row.risk === 'high'
                    ? 'border-danger/40 bg-danger/5 text-danger hover:border-danger hover:bg-danger/10'
                    : 'border-border bg-panel text-ink hover:border-accent hover:text-accent'}"
                >
                  <RotateCcw size={12.5} />
                  <span>{isSimple ? '撤销这次修改' : '一键回滚'}</span>
                </button>
              {/if}
            </div>

            {#if !isSimple && isOpen}
              <div class="border-t border-border/70 bg-surface/60 px-5 py-3 text-[11.5px] space-y-2">
                <div class="flex flex-wrap gap-4 text-ink-subtle font-mono">
                  <span>action: {row.actionId}</span>
                  <span>module: {row.module}</span>
                  <span>risk: {row.risk}</span>
                  {#if row.snapshotId}
                    <span>snapshot: {row.snapshotId.slice(0, 8)}</span>
                  {/if}
                </div>
                {#if row.errorMessage}
                  <div class="rounded bg-danger/10 px-3 py-1.5 text-danger">{row.errorMessage}</div>
                {/if}
                <div class="grid grid-cols-1 gap-3 md:grid-cols-2 font-mono text-[11px]">
                  <div>
                    <div class="mb-1 text-ink-subtle">修改前 (Before)</div>
                    <pre class="max-h-40 overflow-auto rounded-lg border border-border bg-panel p-2.5 text-ink-muted">{prettyJson(row.beforeJson)}</pre>
                  </div>
                  <div>
                    <div class="mb-1 text-ink-subtle">修改后 (After)</div>
                    <pre class="max-h-40 overflow-auto rounded-lg border border-border bg-panel p-2.5 text-ink">{prettyJson(row.afterJson)}</pre>
                  </div>
                </div>
              </div>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
  </section>

  {#if isSimple}
    <div class="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-dashed border-border bg-surface/50 px-4 py-3 text-[12px] text-ink-subtle">
      <span>已自动隐藏修改前后 JSON 代码对比、沙盒演练与 UAC 提权通道调试。</span>
      <button type="button" onclick={() => void appStore.setUiMode('expert')} class="shrink-0 font-medium text-accent hover:underline cursor-pointer">
        需要时点此切换到专业模式 →
      </button>
    </div>
  {/if}
  {/if}
</div>

{#if pendingHighRollback}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    use:portal
    class="fixed inset-0 z-50 flex items-center justify-center bg-black/52 p-4 backdrop-blur-sm"
    onclick={(e) => {
      if (e.target === e.currentTarget) pendingHighRollback = null;
    }}
    onkeydown={(e) => {
      if (e.key === 'Escape') pendingHighRollback = null;
    }}
  >
    <div
      class="dialog-in w-full max-w-md rounded-2xl border border-danger/35 shadow-2xl overflow-hidden"
      style="background-color: var(--bg-solid);"
      role="dialog"
      aria-modal="true"
    >
      <div class="flex items-center justify-between border-b border-border px-5 py-3.5">
        <div class="flex items-center gap-2 text-danger">
          <AlertTriangle size={16} />
          <h3 class="text-[14.5px] font-semibold">确认执行高风险回滚？</h3>
        </div>
        <button
          type="button"
          onclick={() => (pendingHighRollback = null)}
          class="rounded-md p-1 text-ink-subtle hover:bg-panel-alt hover:text-ink cursor-pointer"
        >
          <X size={15} />
        </button>
      </div>
      <div class="space-y-3 p-5 text-[12.5px] leading-relaxed text-ink-muted">
        <p>
          即将从快照回滚高风险操作：<strong class="text-ink">「{pendingHighRollback.title}」</strong>。
        </p>
        <div class="rounded-lg border border-border bg-panel-alt px-3 py-2 text-[12px] text-ink-subtle">
          {pendingHighRollback.summary}
        </div>
        <p class="text-[12px] text-warn">
          该操作涉及系统关键配置、服务、策略或证书信任状态，回滚时可能触发 UAC 管理员确认，请核对无误后再继续。
        </p>
      </div>
      <div class="flex justify-end gap-2 border-t border-border bg-panel-alt px-5 py-3">
        <button
          type="button"
          onclick={() => (pendingHighRollback = null)}
          class="rounded-full border border-border px-3.5 py-1.5 text-[12px] text-ink-muted hover:text-ink cursor-pointer"
        >
          取消
        </button>
        <button
          type="button"
          onclick={() => void confirmHighRollback()}
          disabled={!!appStore.busyLabel}
          class="rounded-full bg-danger px-4 py-1.5 text-[12px] font-medium text-white hover:opacity-90 disabled:opacity-50 cursor-pointer"
        >
          确认高风险回滚
        </button>
      </div>
    </div>
  </div>
{/if}
