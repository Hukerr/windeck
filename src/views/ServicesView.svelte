<script lang="ts">
  import { onMount } from 'svelte';
  import {
    CalendarClock,
    Lock,
    Play,
    RefreshCw,
    RotateCcw,
    Search,
    Server,
    Shield,
    ShieldAlert,
    Square,
  } from 'lucide-svelte';
  import ModeToggle from '../components/ModeToggle.svelte';
  import { api, formatApiError } from '../lib/api';
  import { appStore } from '../lib/stores/app.svelte';
  import type { ScheduledTaskEntry, ServiceEntry, ServicesSnapshot } from '../lib/types';

  let svcData = $state<ServicesSnapshot | null>(null);
  let loading = $state(false);
  let activeTab = $state<'services' | 'tasks'>('services');
  $effect(() => {
    void appStore.tabRequestNonce;
    const tab = appStore.consumeTabFor('services');
    if (tab === 'tasks' || tab === 'services') activeTab = tab;
  });
  let search = $state('');
  let svcFilter = $state<'all' | 'running' | 'suggest' | 'disabled'>('all');
  let includeMsServices = $state(false);
  let includeMsTasks = $state(false);
  let warnSvc = $state<{ svc: ServiceEntry; nextAction: 'stop' | 'manual' | 'disabled' } | null>(null);

  let isSimple = $derived(appStore.settings.uiMode === 'simple');

  async function refresh() {
    if (!appStore.inTauri) return;
    loading = true;
    try {
      svcData = await api.getServicesSnapshot(
        !isSimple && includeMsServices,
        !isSimple && includeMsTasks,
      );
      warnSvc = null;
    } catch (err) {
      appStore.pushToast('error', `扫描服务与任务失败：${formatApiError(err)}`);
    } finally {
      loading = false;
    }
  }

  async function controlService(name: string, displayName: string, op: 'start' | 'stop' | 'restart') {
    warnSvc = null;
    const verb = op === 'start' ? '启动' : op === 'stop' ? '停止' : '重启';
    appStore.busyLabel = `正在${verb}服务「${displayName}」…`;
    try {
      const res = await api.executeAction('service.control', { name, op });
      await Promise.all([refresh(), appStore.refreshElevation()]);
      appStore.pushToast('ok', `${res.message}（可一键撤销）`);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function setStartMode(name: string, displayName: string, startMode: string) {
    warnSvc = null;
    appStore.busyLabel = `正在修改「${displayName}」启动方式…`;
    try {
      const res = await api.executeAction('service.start_mode.set', { name, startMode });
      await Promise.all([refresh(), appStore.refreshElevation()]);
      appStore.pushToast('ok', `${res.message}（可一键撤销）`);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  function requestSimpleStopOrMode(svc: ServiceEntry, nextAction: 'stop' | 'manual' | 'disabled') {
    if (svc.advice === 'recommend_keep') {
      warnSvc = { svc, nextAction };
      return;
    }
    if (nextAction === 'stop') {
      void controlService(svc.name, svc.displayName, 'stop');
    } else {
      void setStartMode(svc.name, svc.displayName, nextAction);
    }
  }

  async function toggleTask(t: ScheduledTaskEntry) {
    appStore.busyLabel = `${t.enabled ? '正在关闭' : '正在开启'}计划任务「${t.name}」…`;
    try {
      const res = await api.executeAction('task.toggle', {
        fullPath: t.fullPath,
        enabled: !t.enabled,
        currentEnabled: t.enabled,
      });
      await Promise.all([refresh(), appStore.refreshElevation()]);
      appStore.pushToast('ok', `${res.message}（可一键撤销）`);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function runTask(t: ScheduledTaskEntry) {
    appStore.busyLabel = `正在运行计划任务「${t.name}」…`;
    try {
      const res = await api.executeAction('task.run_now', { fullPath: t.fullPath });
      await Promise.all([refresh(), appStore.refreshElevation()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  function modeLabel(m: string): string {
    if (m === 'auto') return '开机自动';
    if (m === 'delayed') return '延迟自动';
    if (m === 'manual') return '按需手动';
    if (m === 'disabled') return '已禁用';
    return m;
  }

  function adviceClass(a: ServiceEntry['advice']): string {
    if (a === 'recommend_keep') return 'bg-ok/15 text-ok';
    if (a === 'recommend_disable') return 'bg-danger/15 text-danger';
    if (a === 'safe_to_manual') return 'bg-warn/15 text-warn';
    return 'bg-surface text-ink-subtle ring-1 ring-border';
  }

  let filteredServices = $derived.by(() => {
    if (!svcData) return [];
    const q = search.trim().toLowerCase();
    return svcData.services.filter((s) => {
      if (isSimple && s.vendorGroup === 'microsoft') return false;
      if (svcFilter === 'running' && s.state.toLowerCase() !== 'running') return false;
      if (svcFilter === 'suggest' && s.advice !== 'safe_to_manual' && s.advice !== 'recommend_disable') return false;
      if (svcFilter === 'disabled' && s.startMode !== 'disabled') return false;
      if (!q) return true;
      return (
        s.displayName.toLowerCase().includes(q) ||
        s.name.toLowerCase().includes(q) ||
        s.friendlyDesc.toLowerCase().includes(q) ||
        s.pathName.toLowerCase().includes(q)
      );
    });
  });

  let filteredTasks = $derived.by(() => {
    if (!svcData) return [];
    const q = search.trim().toLowerCase();
    return svcData.tasks.filter((t) => {
      if (isSimple && t.group === 'microsoft') return false;
      if (!q) return true;
      return (
        t.name.toLowerCase().includes(q) ||
        t.fullPath.toLowerCase().includes(q) ||
        t.friendlyDesc.toLowerCase().includes(q) ||
        t.actionCommand.toLowerCase().includes(q)
      );
    });
  });

  let thirdPartyAllCount = $derived(
    svcData ? svcData.services.filter((s) => s.vendorGroup === 'third_party').length : 0,
  );
  let suggestCount = $derived(
    svcData
      ? svcData.services.filter(
          (s) =>
            s.vendorGroup === 'third_party' &&
            (s.advice === 'safe_to_manual' || s.advice === 'recommend_disable'),
        ).length
      : 0,
  );

  onMount(() => {
    void refresh();
  });
  $effect(() => {
    appStore.visibleTab = activeTab;
    return () => { appStore.visibleTab = null; };
  });
</script>

<div class="mx-auto {isSimple ? 'max-w-5xl space-y-4' : 'max-w-6xl space-y-5'}" data-qs-busy={warnSvc ? true : undefined}>
  <!-- Mode Header -->
  <section class="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-panel px-5 py-4">
    <div class="space-y-0.5">
      {#if isSimple}
        <h2 class="text-[16px] font-semibold text-ink">
          {#if svcData}
            已隔离保护 <span class="font-mono text-ok">{svcData.hiddenMicrosoftServices}</span> 个微软系统服务 · 当前 <span class="font-mono text-accent">{svcData.runningThirdParty}</span> 个第三方服务运行中
          {:else}
            正在扫描后台服务与计划任务…
          {/if}
        </h2>
        <p class="text-[12.5px] text-ink-subtle">
          不确定用途的服务建议先改成<strong>「按需手动」</strong>（软件打开时才会启动），比直接禁用更稳妥；所有改动都能一键撤销。
        </p>
      {:else}
        <h2 class="text-[15.5px] font-semibold text-ink">服务与计划任务 · 专业模式（SCM + Task Scheduler）</h2>
        <p class="text-[12px] text-ink-subtle">
          核心系统保护服务在 Rust 提权层硬锁定禁止停用；支持查看原始服务名、PID、登录账户、命令行路径与计划任务返回码。
        </p>
      {/if}
    </div>
    <div class="flex flex-wrap items-center gap-2">
      <ModeToggle />
      <button
        type="button"
        onclick={() => { api.invalidateCache('services:'); void refresh(); }}
        disabled={loading || !appStore.inTauri}
        class="flex items-center gap-1.5 rounded-lg border border-border bg-panel-alt px-2.5 py-1.5 text-[12px] font-medium text-ink-muted hover:text-ink disabled:opacity-50 cursor-pointer"
      >
        <RefreshCw size={13.5} class={loading ? 'animate-spin' : ''} />
        <span>刷新</span>
      </button>
    </div>
  </section>

  <!-- Sub-tabs & Search Bar -->
  <section class="flex flex-wrap items-center justify-between gap-3">
    <div class="flex items-center gap-2">
      <button
        type="button"
        onclick={() => (activeTab = 'services')}
        class="flex items-center gap-1.5 rounded-xl border px-3.5 py-2 text-[13px] font-medium transition-colors cursor-pointer {activeTab === 'services'
          ? 'border-accent bg-accent-soft text-ink'
          : 'border-border bg-panel text-ink-muted hover:text-ink'}"
      >
        <Server size={14.5} class={activeTab === 'services' ? 'text-accent' : ''} />
        <span>{isSimple ? `第三方后台服务 (${thirdPartyAllCount})` : `Windows 服务 (${svcData?.services.length ?? 0})`}</span>
      </button>
      <button
        type="button"
        onclick={() => (activeTab = 'tasks')}
        class="flex items-center gap-1.5 rounded-xl border px-3.5 py-2 text-[13px] font-medium transition-colors cursor-pointer {activeTab === 'tasks'
          ? 'border-accent bg-accent-soft text-ink'
          : 'border-border bg-panel text-ink-muted hover:text-ink'}"
      >
        <CalendarClock size={14.5} class={activeTab === 'tasks' ? 'text-accent' : ''} />
        <span>{isSimple ? `后台定时任务 (${filteredTasks.length})` : `计划任务 (${svcData?.tasks.length ?? 0})`}</span>
      </button>
    </div>

    <div class="flex flex-wrap items-center gap-2">
      {#if !isSimple && activeTab === 'services'}
        <label class="flex items-center gap-1.5 rounded-lg border border-border bg-panel px-2.5 py-1.5 text-[12px] text-ink-muted cursor-pointer select-none">
          <input
            type="checkbox"
            bind:checked={includeMsServices}
            onchange={() => void refresh()}
            class="h-3.5 w-3.5 accent-accent cursor-pointer"
          />
          <span>显示微软系统服务 ({svcData?.hiddenMicrosoftServices ?? 0})</span>
        </label>
      {:else if !isSimple && activeTab === 'tasks'}
        <label class="flex items-center gap-1.5 rounded-lg border border-border bg-panel px-2.5 py-1.5 text-[12px] text-ink-muted cursor-pointer select-none">
          <input
            type="checkbox"
            bind:checked={includeMsTasks}
            onchange={() => void refresh()}
            class="h-3.5 w-3.5 accent-accent cursor-pointer"
          />
          <span>显示 Microsoft 系统任务 ({svcData?.hiddenMicrosoftTasks ?? 0})</span>
        </label>
      {/if}

      <div class="relative">
        <Search size={13.5} class="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-ink-subtle" />
        <input
          bind:value={search}
          type="text"
          placeholder={activeTab === 'services' ? '搜索服务名或说明…' : '搜索计划任务…'}
          class="w-56 rounded-lg border border-border bg-panel py-1.5 pr-3 pl-8 text-[12.5px] text-ink outline-none focus:border-accent"
        />
      </div>
    </div>
  </section>

  <!-- ==================== SERVICES TAB ==================== -->
  {#if activeTab === 'services'}
    <div class="flex flex-wrap items-center gap-1.5 text-[12px]">
      {#each [
        { id: 'all', label: '全部' },
        { id: 'running', label: '正在运行' },
        { id: 'suggest', label: `可精简 / 更新器 (${suggestCount})` },
        { id: 'disabled', label: '已禁用' },
      ] as pill}
        <button
          type="button"
          onclick={() => (svcFilter = pill.id as typeof svcFilter)}
          class="rounded-full px-3 py-1 font-medium cursor-pointer {svcFilter === pill.id
            ? 'bg-ink text-panel'
            : 'border border-border bg-panel text-ink-muted hover:text-ink'}"
        >
          {pill.label}
        </button>
      {/each}
    </div>

    <section class="overflow-hidden rounded-xl border border-border bg-panel">
      {#if loading && !svcData}
        <div class="py-14 text-center text-[13px] text-ink-subtle">正在扫描本机后台服务…</div>
      {:else if filteredServices.length === 0}
        <div class="py-12 text-center text-[13px] text-ink-subtle">没有符合条件的后台服务。</div>
      {:else}
        <div class="divide-y divide-border">
          {#each filteredServices as svc (svc.name)}
            {@const running = svc.state.toLowerCase() === 'running'}
            {@const confirming = warnSvc?.svc.name === svc.name}
            <div class="transition-colors hover:bg-panel-alt/60">
              <div class="flex flex-wrap items-center justify-between gap-3 px-5 py-3.5">
                <div class="min-w-0 flex-1 space-y-0.5">
                  <div class="flex flex-wrap items-center gap-1.5">
                    <span class="inline-flex h-2 w-2 shrink-0 rounded-full {running ? 'bg-ok' : 'bg-border-strong'}"></span>
                    <span class="truncate text-[13.5px] font-semibold {svc.startMode === 'disabled' ? 'text-ink-subtle' : 'text-ink'}">
                      {svc.displayName}
                    </span>
                    {#if !isSimple}
                      <span class="font-mono text-[11px] text-ink-subtle">({svc.name})</span>
                    {/if}
                    <span class="rounded-full px-2 py-0.5 text-[10.5px] font-medium {adviceClass(svc.advice)}">
                      {#if svc.protected}<Lock size={9.5} class="mr-0.5 inline" />{/if}{svc.adviceLabel}
                    </span>
                    <span class="rounded bg-surface px-1.5 py-0.5 text-[10.5px] text-ink-muted ring-1 ring-border">
                      {running ? '运行中' : '已停止'} · {modeLabel(svc.startMode)}
                    </span>
                  </div>
                  <p class="text-[12px] text-ink-muted leading-relaxed">{svc.friendlyDesc}</p>
                  {#if !isSimple && svc.pathName}
                    <div class="truncate font-mono text-[10.5px] text-ink-subtle" title={svc.pathName}>
                      {svc.pathName} {svc.pid > 0 ? `· PID ${svc.pid}` : ''} {svc.startName ? `· ${svc.startName}` : ''}
                    </div>
                  {/if}
                </div>

                {#if svc.protected}
                  <span class="inline-flex shrink-0 items-center gap-1 rounded-lg border border-ok/30 bg-ok/10 px-2.5 py-1 text-[11.5px] font-medium text-ok">
                    <Shield size={12.5} /> 核心已保护
                  </span>
                {:else}
                  <div class="flex shrink-0 flex-wrap items-center gap-1.5">
                    <select
                      aria-label={`${svc.displayName} 启动方式`}
                      value={svc.startMode}
                      disabled={!!appStore.busyLabel}
                      onchange={(e) => {
                        const next = e.currentTarget.value;
                        if (isSimple && (next === 'manual' || next === 'disabled')) {
                          requestSimpleStopOrMode(svc, next);
                        } else {
                          void setStartMode(svc.name, svc.displayName, next);
                        }
                      }}
                      class="rounded-lg border border-border bg-surface px-2 py-1 text-[12px] text-ink outline-none focus:border-accent"
                    >
                      <option value="auto">开机自动</option>
                      <option value="delayed">延迟自动</option>
                      <option value="manual">按需手动</option>
                      <option value="disabled">已禁用</option>
                    </select>

                    {#if running}
                      <button
                        type="button"
                        onclick={() =>
                          isSimple
                            ? requestSimpleStopOrMode(svc, 'stop')
                            : void controlService(svc.name, svc.displayName, 'stop')}
                        disabled={!!appStore.busyLabel}
                        title="停止运行"
                        class="flex items-center gap-1 rounded-lg border border-border bg-panel px-2.5 py-1 text-[11.5px] font-medium text-ink-muted hover:border-danger/50 hover:text-danger cursor-pointer"
                      >
                        <Square size={11} /><span>停止</span>
                      </button>
                      {#if !isSimple}
                        <button
                          type="button"
                          onclick={() => void controlService(svc.name, svc.displayName, 'restart')}
                          disabled={!!appStore.busyLabel}
                          title="重启服务"
                          class="rounded-lg border border-border bg-panel p-1.5 text-ink-subtle hover:border-accent hover:text-accent cursor-pointer"
                        >
                          <RotateCcw size={12.5} />
                        </button>
                      {/if}
                    {:else}
                      <button
                        type="button"
                        onclick={() => void controlService(svc.name, svc.displayName, 'start')}
                        disabled={!!appStore.busyLabel || svc.startMode === 'disabled'}
                        title={svc.startMode === 'disabled' ? '请先将启动方式改为手动或自动' : '立即启动'}
                        class="flex items-center gap-1 rounded-lg border border-border bg-panel px-2.5 py-1 text-[11.5px] font-medium text-ink hover:border-accent hover:text-accent disabled:opacity-40 cursor-pointer"
                      >
                        <Play size={11} /><span>启动</span>
                      </button>
                    {/if}
                  </div>
                {/if}
              </div>

              {#if confirming && warnSvc}
                <div class="mx-5 mb-3 flex flex-wrap items-center justify-between gap-2 rounded-lg border border-warn/45 bg-warn/10 px-3.5 py-2.5 text-[12px]">
                  <div class="flex items-center gap-2 text-ink">
                    <ShieldAlert size={15} class="shrink-0 text-warn" />
                    <span><strong>温馨提示：</strong>该服务为驱动或远程控制软件（{svc.friendlyDesc}），确定要修改吗？</span>
                  </div>
                  <div class="flex items-center gap-2">
                    <button type="button" onclick={() => { warnSvc = null; void refresh(); }} class="rounded-md border border-border bg-panel px-2.5 py-1 text-[11.5px] text-ink cursor-pointer">先保留</button>
                    <button
                      type="button"
                      onclick={() => {
                        const a = warnSvc!.nextAction;
                        if (a === 'stop') void controlService(svc.name, svc.displayName, 'stop');
                        else void setStartMode(svc.name, svc.displayName, a);
                      }}
                      class="rounded-md bg-warn px-2.5 py-1 text-[11.5px] font-medium text-white cursor-pointer"
                    >
                      确定修改
                    </button>
                  </div>
                </div>
              {/if}
            </div>
          {/each}
        </div>
      {/if}
    </section>

  <!-- ==================== TASKS TAB ==================== -->
  {:else}
    <section class="overflow-hidden rounded-xl border border-border bg-panel">
      {#if loading && !svcData}
        <div class="py-14 text-center text-[13px] text-ink-subtle">正在读取计划任务…</div>
      {:else if filteredTasks.length === 0}
        <div class="py-12 text-center text-[13px] text-ink-subtle">没有符合条件的计划任务。</div>
      {:else}
        <div class="divide-y divide-border">
          {#each filteredTasks as t (t.fullPath)}
            <div class="flex flex-wrap items-center justify-between gap-3 px-5 py-3.5 hover:bg-panel-alt/60">
              <div class="min-w-0 flex-1 space-y-0.5">
                <div class="flex flex-wrap items-center gap-1.5">
                  <span class="truncate text-[13.5px] font-semibold {t.enabled ? 'text-ink' : 'text-ink-subtle'}">
                    {t.name}
                  </span>
                  <span class="rounded-full px-2 py-0.5 text-[10px] font-medium {t.group === 'pccontrol' ? 'bg-accent-soft text-accent' : t.group === 'microsoft' ? 'bg-surface text-ink-subtle ring-1 ring-border' : 'bg-warn/15 text-warn'}">
                    {t.group === 'pccontrol' ? '本软件托管' : t.group === 'microsoft' ? '微软系统' : '第三方软件'}
                  </span>
                  <span class="rounded bg-surface px-1.5 py-0.5 text-[10.5px] text-ink-muted ring-1 ring-border">
                    {t.triggerSummary}
                  </span>
                </div>
                <p class="text-[12px] text-ink-muted">{t.friendlyDesc}</p>
                {#if !isSimple}
                  <div class="flex flex-wrap gap-3 font-mono text-[10.5px] text-ink-subtle">
                    <span>{t.fullPath}</span>
                    {#if t.nextRunTime}<span>下次：{t.nextRunTime}</span>{/if}
                    {#if t.lastRunTime}<span>上次：{t.lastRunTime}</span>{/if}
                    {#if t.lastTaskResult !== null}<span>码：0x{(t.lastTaskResult >>> 0).toString(16)}</span>{/if}
                  </div>
                  {#if t.actionCommand}
                    <div class="truncate font-mono text-[10.5px] text-ink-subtle" title={t.actionCommand}>
                      执行：{t.actionCommand}
                    </div>
                  {/if}
                {/if}
              </div>

              <div class="flex shrink-0 items-center gap-2">
                {#if !isSimple}
                  <button
                    type="button"
                    onclick={() => void runTask(t)}
                    disabled={!!appStore.busyLabel}
                    title="立即运行一次"
                    class="rounded-lg border border-border bg-panel p-1.5 text-ink-subtle hover:border-accent hover:text-accent cursor-pointer"
                  >
                    <Play size={12.5} />
                  </button>
                {/if}
                <span class="hidden text-[11.5px] sm:inline {t.enabled ? 'text-accent' : 'text-ink-subtle'}">
                  {t.enabled ? '已启用' : '已禁用'}
                </span>
                <button
                  type="button"
                  role="switch"
                  aria-checked={t.enabled}
                  aria-label={`切换任务 ${t.name}`}
                  disabled={!!appStore.busyLabel}
                  onclick={() => void toggleTask(t)}
                  class="relative inline-flex h-5.5 w-10 shrink-0 items-center rounded-full transition-colors cursor-pointer {t.enabled ? 'bg-accent' : 'bg-border-strong'}"
                >
                  <span class="inline-block h-4 w-4 transform rounded-full bg-white shadow-xs transition-transform {t.enabled ? 'translate-x-5' : 'translate-x-0.5'}"></span>
                </button>
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </section>
  {/if}

  {#if isSimple}
    <div class="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-dashed border-border bg-surface/50 px-4 py-3 text-[12px] text-ink-subtle">
      <span>已自动隐藏微软原生系统服务/任务、原始服务键名、PID、登录账户与命令行路径，避免误停导致系统故障。</span>
      <button type="button" onclick={() => void appStore.setUiMode('expert')} class="shrink-0 font-medium text-accent hover:underline cursor-pointer">
        需要时点此切换到专业模式 →
      </button>
    </div>
  {/if}
</div>
