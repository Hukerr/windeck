<script lang="ts">
  import { onMount } from 'svelte';
  import {
    AlertTriangle,
    AppWindow,
    ChevronDown,
    ChevronRight,
    Cpu,
    Download,
    FolderOpen,
    Info,
    Plus,
    RefreshCw,
    Search,
    Shield,
    ShieldAlert,
    Sparkles,
    Trash2,
    X,
  } from 'lucide-svelte';
  import { api, formatApiError } from '../lib/api';
  import { appStore } from '../lib/stores/app.svelte';
  import type { StartupInventory, StartupItem } from '../lib/types';

  let inventory = $state<StartupInventory | null>(null);
  let loading = $state(false);
  let query = $state('');

  // Simple mode state
  let simpleTab = $state<'common' | 'on' | 'suggest' | 'off'>('common');
  let showProtectedGroup = $state(false);
  let expandedDetailId = $state<string | null>(null);
  let warnToggleItem = $state<StartupItem | null>(null);

  // Expert mode state
  let includeSystemTasks = $state(false);
  let sourceFilter = $state('all');
  let statusFilter = $state<'all' | 'enabled' | 'disabled' | 'broken'>('all');
  let confirmDeleteId = $state<string | null>(null);

  // Add modal state
  let addOpen = $state(false);
  let newName = $state('');
  let newExePath = $state('');
  let newArgs = $state('');
  let newWorkDir = $state('');
  let newTarget = $state<'hkcu_run' | 'hklm_run' | 'scheduled_task'>('hkcu_run');
  let newDelaySecs = $state(0);
  let newRunElevated = $state(false);

  let isSimple = $derived(appStore.settings.uiMode === 'simple');
  let effectiveAddTarget = $derived(
    newDelaySecs > 0 || newRunElevated ? 'scheduled_task' : newTarget,
  );

  // Detect duplicate display names (e.g. OneDrive in both Run & Task Scheduler) to show subtle tag.
  let dupNameCounts = $derived.by(() => {
    const map: Record<string, number> = {};
    for (const it of inventory?.items ?? []) {
      map[it.displayName] = (map[it.displayName] ?? 0) + 1;
    }
    return map;
  });

  function matchesQuery(it: StartupItem, q: string): boolean {
    if (!q) return true;
    const hay = `${it.displayName} ${it.name} ${it.friendlyDesc} ${it.command} ${it.sourceLabel} ${it.location} ${it.publisherOrAuthor ?? ''}`.toLowerCase();
    return hay.includes(q);
  }

  // Simple mode buckets (hide RunOnce & system tasks noise unless searched/expanded)
  let simpleCommonAll = $derived.by(() =>
    (inventory?.items ?? []).filter(
      (it) => !it.isSystemTask && (it.category === 'app' || it.category === 'updater'),
    ),
  );
  let simpleProtectedAll = $derived.by(() =>
    (inventory?.items ?? []).filter(
      (it) => !it.isSystemTask && (it.category === 'hardware' || it.category === 'system'),
    ),
  );

  let simpleEnabledCount = $derived(simpleCommonAll.filter((it) => it.enabled).length);
  let simpleDisabledCount = $derived(simpleCommonAll.filter((it) => !it.enabled).length);
  let simpleSuggestOffCount = $derived(
    simpleCommonAll.filter((it) => it.enabled && (it.advice === 'recommend_disable' || !it.targetExists)).length,
  );

  let simpleFilteredCommon = $derived.by(() => {
    const q = query.trim().toLowerCase();
    return simpleCommonAll.filter((it) => {
      if (!matchesQuery(it, q)) return false;
      if (simpleTab === 'on') return it.enabled;
      if (simpleTab === 'off') return !it.enabled;
      if (simpleTab === 'suggest') {
        return it.enabled && (it.advice === 'recommend_disable' || !it.targetExists);
      }
      return true;
    });
  });

  let simpleActiveList = $derived(
    simpleFilteredCommon
      .filter((it) => it.enabled)
      .sort((a, b) => {
        // Put updaters / recommended-off cleanly after or sortable by category
        const rank = (x: StartupItem) =>
          !x.targetExists ? 0 : x.advice === 'recommend_disable' ? 1 : x.category === 'app' ? 2 : 3;
        return rank(a) - rank(b) || a.displayName.localeCompare(b.displayName, 'zh-CN');
      }),
  );

  let simpleInactiveList = $derived(
    simpleFilteredCommon
      .filter((it) => !it.enabled)
      .sort((a, b) => a.displayName.localeCompare(b.displayName, 'zh-CN')),
  );

  let simpleProtectedFiltered = $derived.by(() => {
    const q = query.trim().toLowerCase();
    return simpleProtectedAll
      .filter((it) => matchesQuery(it, q))
      .sort((a, b) => Number(b.enabled) - Number(a.enabled) || a.displayName.localeCompare(b.displayName, 'zh-CN'));
  });

  // Expert mode filtered items (preserves full Phase 1 behavior)
  let expertFilteredItems = $derived.by(() => {
    if (!inventory) return [];
    const q = query.trim().toLowerCase();
    return inventory.items.filter((it) => {
      if (sourceFilter !== 'all') {
        if (
          sourceFilter === 'reg_hkcu' &&
          !['hkcu_run', 'hkcu_run_once', 'hkcu_run_wow64', 'hkcu_run_once_wow64', 'hkcu_policy_run'].includes(
            it.source,
          )
        ) {
          return false;
        } else if (
          sourceFilter === 'reg_hklm' &&
          !['hklm_run', 'hklm_run_once', 'hklm_run_wow64', 'hklm_run_once_wow64', 'hklm_policy_run'].includes(
            it.source,
          )
        ) {
          return false;
        } else if (
          sourceFilter === 'folder' &&
          !['folder_user', 'folder_common'].includes(it.source)
        ) {
          return false;
        } else if (
          !['reg_hkcu', 'reg_hklm', 'folder'].includes(sourceFilter) &&
          it.source !== sourceFilter
        ) {
          return false;
        }
      }
      if (statusFilter === 'enabled' && !it.enabled) return false;
      if (statusFilter === 'disabled' && it.enabled) return false;
      if (statusFilter === 'broken' && it.targetExists) return false;
      return matchesQuery(it, q);
    });
  });

  function needsDisableConfirm(item: StartupItem): boolean {
    if (!isSimple || !item.enabled) return false;
    if (item.advice === 'recommend_keep') return true;
    const low = `${item.displayName} ${item.name}`.toLowerCase();
    return low.includes('gameviewer') || low.includes('向日葵') || low.includes('sunlogin');
  }

  function simpleSourceHint(item: StartupItem): string {
    if (item.source === 'scheduled_task') return '后台计划任务';
    if (item.source === 'folder_user' || item.source === 'folder_common') return '启动文件夹';
    if (item.source === 'uwp_task') return '商店应用';
    if (item.source === 'hkcu_policy_run' || item.source === 'hklm_policy_run') return '组策略启动';
    return '常规启动';
  }

  function adviceBadgeClass(item: StartupItem): string {
    if (!item.targetExists) return 'bg-danger/15 text-danger';
    if (item.advice === 'recommend_disable') return 'bg-warn/15 text-warn';
    if (item.advice === 'recommend_keep') return 'bg-ok/15 text-ok';
    if (item.advice === 'safe_to_disable') return 'bg-surface text-ink-muted ring-1 ring-border';
    return 'bg-accent-soft text-accent';
  }

  function avatarColors(category: string, enabled: boolean): string {
    if (!enabled) return 'bg-surface text-ink-subtle border-border';
    if (category === 'updater') return 'bg-warn/12 text-warn border-warn/30';
    if (category === 'hardware') return 'bg-accent-soft text-accent border-accent/25';
    if (category === 'system') return 'bg-ok/12 text-ok border-ok/30';
    return 'bg-accent-soft text-accent border-accent/25';
  }

  function avatarInitial(name: string): string {
    const clean = name.trim();
    return clean ? clean.slice(0, 1).toUpperCase() : '?';
  }

  async function refresh() {
    if (!appStore.inTauri) return;
    loading = true;
    try {
      inventory = await api.getStartupInventory(!isSimple && includeSystemTasks);
    } catch (err) {
      appStore.pushToast('error', `扫描自启动项失败：${formatApiError(err)}`);
    } finally {
      loading = false;
    }
  }

  function requestToggle(item: StartupItem) {
    if (!item.canToggle || !!appStore.busyLabel) return;
    if (needsDisableConfirm(item)) {
      warnToggleItem = item;
      return;
    }
    void toggleItem(item);
  }

  async function toggleItem(item: StartupItem) {
    warnToggleItem = null;
    if (!item.canToggle) return;
    appStore.busyLabel = `${item.enabled ? '正在关闭' : '正在开启'}「${item.displayName}」自启动…`;
    try {
      await api.executeAction('startup.item.toggle', {
        source: item.source,
        rawKey: item.rawKey,
        rawName: item.rawName,
        enabled: !item.enabled,
      });
      await Promise.all([refresh(), appStore.refreshElevation(), appStore.refreshOverview()]);
      appStore.pushToast(
        'ok',
        `${item.enabled ? '已关闭' : '已开启'}「${item.displayName}」开机自启动`,
      );
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function removeItem(item: StartupItem) {
    confirmDeleteId = null;
    appStore.busyLabel = `正在备份快照并删除「${item.displayName}」…`;
    try {
      const res = await api.executeAction('startup.item.remove', {
        source: item.source,
        rawKey: item.rawKey,
        rawName: item.rawName,
      });
      await Promise.all([refresh(), appStore.refreshElevation(), appStore.refreshOverview()]);
      appStore.pushToast('ok', `${res.message}（已自动备份快照）`);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function submitAdd() {
    const cleanExe = newExePath.trim().replace(/^"+|"+$/g, '');
    if (!newName.trim() || !cleanExe) {
      appStore.pushToast('warn', '请填写软件名称与程序路径');
      return;
    }
    appStore.busyLabel = `正在添加「${newName.trim()}」到开机自启动…`;
    try {
      const res = await api.executeAction('startup.item.add', {
        target: effectiveAddTarget,
        name: newName.trim(),
        exePath: cleanExe,
        arguments: newArgs.trim(),
        workingDir: newWorkDir.trim(),
        delaySecs: Math.max(0, Math.min(3600, Math.floor(newDelaySecs || 0))),
        runElevated: newRunElevated,
      });
      addOpen = false;
      newName = '';
      newExePath = '';
      newArgs = '';
      newWorkDir = '';
      newDelaySecs = 0;
      newRunElevated = false;
      await Promise.all([refresh(), appStore.refreshElevation(), appStore.refreshOverview()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function reveal(path: string | null) {
    if (!path) return;
    try {
      await api.revealInExplorer(path);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    }
  }

  function exportSnapshotJson() {
    if (!inventory) return;
    const blob = new Blob([JSON.stringify(inventory, null, 2)], { type: 'application/json' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = `windeck-startup-${new Date().toISOString().slice(0, 10)}.json`;
    a.click();
    URL.revokeObjectURL(url);
    appStore.pushToast('ok', '已导出当前开机自启动清单 JSON 快照');
  }

  onMount(() => {
    void refresh();
  });
</script>

{#snippet simpleRow(item: StartupItem)}
  {@const isDup = (dupNameCounts[item.displayName] ?? 0) > 1}
  {@const detailOpen = expandedDetailId === item.id}
  {@const confirming = warnToggleItem?.id === item.id}
  <div class="transition-colors hover:bg-panel-alt/70">
    <div class="flex items-center gap-3.5 px-4 py-3.5">
      <!-- Friendly Avatar -->
      <div
        class="flex h-9.5 w-9.5 shrink-0 items-center justify-center rounded-xl border text-[14px] font-semibold {avatarColors(item.category, item.enabled)}"
      >
        {#if item.category === 'hardware'}
          <Cpu size={17} />
        {:else if item.category === 'system'}
          <Shield size={17} />
        {:else if item.category === 'updater'}
          <Sparkles size={16} />
        {:else}
          {avatarInitial(item.displayName)}
        {/if}
      </div>

      <!-- Plain-Chinese Title & Description -->
      <div class="min-w-0 flex-1 space-y-0.5">
        <div class="flex flex-wrap items-center gap-1.5">
          <span class="truncate text-[14px] font-semibold {item.enabled ? 'text-ink' : 'text-ink-subtle'}">
            {item.displayName}
          </span>
          {#if isDup}
            <span class="rounded bg-surface px-1.5 py-0.5 text-[10.5px] text-ink-subtle ring-1 ring-border">
              {simpleSourceHint(item)}
            </span>
          {/if}
          <span class="rounded-full px-2 py-0.5 text-[10.5px] font-medium {adviceBadgeClass(item)}">
            {!item.targetExists ? '程序已缺失' : item.adviceLabel}
          </span>
          {#if item.category === 'updater' && item.targetExists}
            <span class="rounded bg-surface px-1.5 py-0.5 text-[10px] text-ink-subtle">
              更新/助手
            </span>
          {/if}
          {#if item.source === 'uwp_task' && !isDup}
            <span class="rounded bg-surface px-1.5 py-0.5 text-[10px] text-ink-subtle">
              商店应用
            </span>
          {/if}
        </div>
        <p class="truncate text-[12.5px] text-ink-muted" title={item.friendlyDesc}>
          {item.friendlyDesc}
        </p>
      </div>

      <!-- Light Detail Trigger -->
      <button
        type="button"
        onclick={() => (expandedDetailId = detailOpen ? null : item.id)}
        class="hidden shrink-0 items-center gap-1 rounded-md px-2 py-1 text-[11.5px] text-ink-subtle transition-colors hover:bg-surface hover:text-ink sm:inline-flex cursor-pointer"
      >
        <span>{detailOpen ? '收起' : '详情'}</span>
        {#if detailOpen}
          <ChevronDown size={12.5} />
        {:else}
          <ChevronRight size={12.5} />
        {/if}
      </button>

      <!-- Clear Big Toggle with Text State -->
      <div class="flex shrink-0 items-center gap-2.5">
        <span class="hidden w-12 text-right text-[12px] font-medium md:inline {item.enabled ? 'text-accent' : 'text-ink-subtle'}">
          {item.enabled ? '已开启' : '已关闭'}
        </span>
        <button
          type="button"
          role="switch"
          aria-checked={item.enabled}
          aria-label={`${item.enabled ? '关闭' : '开启'} ${item.displayName} 开机自启动`}
          disabled={!item.canToggle || !!appStore.busyLabel}
          onclick={() => requestToggle(item)}
          title={item.canToggle
            ? item.enabled
              ? '点击关闭开机自启动（随时可以再打开）'
              : '点击开启开机自启动'
            : '该项暂不支持直接开关，可切到专业模式查看'}
          class="relative inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed {item.enabled
            ? 'bg-accent'
            : 'bg-border-strong'}"
        >
          <span
            class="inline-block h-4.5 w-4.5 transform rounded-full bg-white shadow-xs transition-transform {item.enabled
              ? 'translate-x-5.5'
              : 'translate-x-0.5'}"
          ></span>
        </button>
      </div>
    </div>

    <!-- Gentle safety prompt for critical / remote apps -->
    {#if confirming}
      <div class="mx-4 mb-3 flex flex-wrap items-center justify-between gap-2 rounded-lg border border-warn/45 bg-warn/10 px-3.5 py-2.5 text-[12px]">
        <div class="flex items-center gap-2 text-ink">
          <ShieldAlert size={15} class="shrink-0 text-warn" />
          <span>
            <strong>温馨提示：</strong>{item.friendlyDesc}。确定要关闭它的开机自启动吗？
          </span>
        </div>
        <div class="flex items-center gap-2">
          <button
            type="button"
            onclick={() => (warnToggleItem = null)}
            class="rounded-md border border-border bg-panel px-2.5 py-1 text-[11.5px] text-ink cursor-pointer"
          >
            先保留
          </button>
          <button
            type="button"
            onclick={() => void toggleItem(item)}
            class="rounded-md bg-warn px-2.5 py-1 text-[11.5px] font-medium text-white cursor-pointer"
          >
            仍然关闭
          </button>
        </div>
      </div>
    {/if}

    <!-- Expandable human-friendly detail drawer -->
    {#if detailOpen}
      <div class="mx-4 mb-3 space-y-1.5 rounded-lg border border-border bg-surface/75 px-3.5 py-2.5 text-[11.5px] text-ink-muted">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex flex-wrap gap-x-4 gap-y-1">
            <span>来源：<strong>{simpleSourceHint(item)}</strong></span>
            {#if item.publisherOrAuthor}
              <span>开发商：{item.publisherOrAuthor}</span>
            {/if}
            {#if item.requiresElevation}
              <span class="text-warn">开关此项时 Windows 会弹出管理员确认框</span>
            {/if}
          </div>
          {#if item.targetPath && item.targetExists}
            <button
              type="button"
              onclick={() => void reveal(item.targetPath)}
              class="inline-flex items-center gap-1 rounded border border-border bg-panel px-2 py-0.5 text-[11px] font-medium text-ink hover:border-accent hover:text-accent cursor-pointer"
            >
              <FolderOpen size={12} />
              <span>打开所在文件夹</span>
            </button>
          {/if}
        </div>
        <div class="truncate font-mono text-[11px] text-ink-subtle select-text" title={item.name}>
          原始名称：{item.name}
        </div>
        <div class="truncate font-mono text-[11px] text-ink-subtle select-text" title={item.targetPath ?? item.command}>
          程序位置：{item.targetPath ?? item.command}
        </div>
      </div>
    {/if}
  </div>
{/snippet}

<div class="mx-auto max-w-5xl space-y-4 {isSimple ? '' : 'max-w-6xl'}" data-qs-busy={confirmDeleteId || warnToggleItem ? true : undefined}>
  <!-- Mode Header Banner (Always visible, one-click Simple <-> Expert) -->
  <section class="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-panel px-5 py-4">
    <div class="space-y-0.5">
      {#if isSimple}
        <h2 class="text-[16px] font-semibold text-ink">
          {#if inventory}
            当前有 <span class="font-mono text-accent">{simpleEnabledCount}</span> 个常用软件/助手会随开机自动启动
          {:else}
            正在扫描开机自启动软件…
          {/if}
        </h2>
        <p class="text-[12.5px] text-ink-subtle">
          不想让哪个软件开机自己弹出来，直接把右侧开关关掉就行（不会卸载软件，随时可以再打开）。
          {#if inventory && simpleSuggestOffCount > 0}
            有 <button type="button" onclick={() => (simpleTab = 'suggest')} class="font-medium text-warn underline cursor-pointer">{simpleSuggestOffCount} 个后台更新器/残留项</button> 建议关闭。
          {/if}
        </p>
      {:else}
        <h2 class="text-[15.5px] font-semibold text-ink">开机自启动 · 专业模式（全量系统来源视图）</h2>
        <p class="text-[12px] text-ink-subtle">
          覆盖 Run / RunOnce / WOW64 / 组策略 Run、启动文件夹、计划任务与 MSIX/UWP 商店应用；禁用状态与任务管理器 <code class="font-mono">StartupApproved</code> / <code class="font-mono">SystemAppData</code> 双向同步，删除前自动备份快照。
        </p>
      {/if}
    </div>

    <div class="flex flex-wrap items-center gap-2">
      <!-- Page-level prominent Simple / Expert switch -->
      <div
        class="flex items-center rounded-lg border border-border-strong bg-surface p-0.5 text-[12px]"
        role="group"
        aria-label="切换简单或专业模式"
      >
        <button
          type="button"
          onclick={() => void appStore.setUiMode('simple')}
          class="rounded-md px-3 py-1 font-medium transition-all cursor-pointer {isSimple
            ? 'bg-accent text-accent-ink shadow-2xs'
            : 'text-ink-muted hover:text-ink'}"
        >
          简单模式
        </button>
        <button
          type="button"
          onclick={() => void appStore.setUiMode('expert')}
          class="rounded-md px-3 py-1 font-medium transition-all cursor-pointer {!isSimple
            ? 'bg-accent text-accent-ink shadow-2xs'
            : 'text-ink-muted hover:text-ink'}"
        >
          专业模式
        </button>
      </div>

      <button
        type="button"
        onclick={() => { api.invalidateCache('startup:'); void refresh(); }}
        disabled={loading || !appStore.inTauri}
        title="重新扫描"
        class="flex items-center gap-1.5 rounded-lg border border-border bg-panel-alt px-2.5 py-1.5 text-[12px] font-medium text-ink-muted hover:border-border-strong hover:text-ink disabled:opacity-50 cursor-pointer"
      >
        <RefreshCw size={13.5} class={loading ? 'animate-spin' : ''} />
        <span>刷新</span>
      </button>

      <button
        type="button"
        onclick={() => (addOpen = true)}
        disabled={!appStore.inTauri}
        class="flex items-center gap-1.5 rounded-lg border border-border bg-panel-alt px-3 py-1.5 text-[12px] font-medium text-ink hover:border-accent/50 hover:text-accent disabled:opacity-50 cursor-pointer"
      >
        <Plus size={14} />
        <span>{isSimple ? '添加软件' : '新增自启动'}</span>
      </button>
    </div>
  </section>

  <!-- ==================== SIMPLE MODE ==================== -->
  {#if isSimple}
    <!-- Simple Search & Friendly Pills -->
    <section class="flex flex-wrap items-center justify-between gap-2.5">
      <div class="flex flex-wrap items-center gap-1.5 text-[12.5px]">
        <button
          type="button"
          onclick={() => (simpleTab = 'common')}
          class="rounded-full px-3.5 py-1.5 font-medium transition-colors cursor-pointer {simpleTab === 'common'
            ? 'bg-ink text-panel'
            : 'border border-border bg-panel text-ink-muted hover:text-ink'}"
        >
          全部常用 ({simpleCommonAll.length})
        </button>
        <button
          type="button"
          onclick={() => (simpleTab = 'on')}
          class="rounded-full px-3.5 py-1.5 font-medium transition-colors cursor-pointer {simpleTab === 'on'
            ? 'bg-accent text-accent-ink'
            : 'border border-border bg-panel text-ink-muted hover:text-ink'}"
        >
          正在自启 ({simpleEnabledCount})
        </button>
        {#if simpleSuggestOffCount > 0 || simpleTab === 'suggest'}
          <button
            type="button"
            onclick={() => (simpleTab = 'suggest')}
            class="rounded-full px-3.5 py-1.5 font-medium transition-colors cursor-pointer {simpleTab === 'suggest'
              ? 'bg-warn text-white'
              : 'border border-warn/35 bg-warn/10 text-warn hover:opacity-85'}"
          >
            建议关掉 ({simpleSuggestOffCount})
          </button>
        {/if}
        <button
          type="button"
          onclick={() => (simpleTab = 'off')}
          class="rounded-full px-3.5 py-1.5 font-medium transition-colors cursor-pointer {simpleTab === 'off'
            ? 'bg-ink text-panel'
            : 'border border-border bg-panel text-ink-muted hover:text-ink'}"
        >
          已关闭 ({simpleDisabledCount})
        </button>
      </div>

      <div class="relative">
        <Search size={14} class="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-ink-subtle" />
        <input
          bind:value={query}
          type="text"
          placeholder="搜软件名，如 微信、Chrome、夸克…"
          class="w-64 rounded-full border border-border bg-panel py-1.5 pr-3.5 pl-9 text-[12.5px] text-ink outline-none focus:border-accent"
        />
      </div>
    </section>

    {#if loading && !inventory}
      <div class="rounded-xl border border-border bg-panel py-16 text-center text-[13px] text-ink-subtle">
        正在识别本机开机自启动软件…
      </div>
    {:else}
      <!-- Currently Enabled Apps (Always on top for quick disabling!) -->
      {#if simpleTab !== 'off'}
        <section class="overflow-hidden rounded-xl border border-border bg-panel">
          <div class="flex items-center justify-between border-b border-border bg-panel-alt px-4 py-2.5">
            <div class="flex items-center gap-2 text-[12.5px] font-semibold text-ink">
              <span class="inline-block h-2 w-2 rounded-full bg-accent"></span>
              <span>
                {simpleTab === 'suggest' ? '建议关闭的后台更新器 / 残留项' : '正在开机自启的软件'}
              </span>
              <span class="font-mono text-[11.5px] font-normal text-ink-subtle">({simpleActiveList.length})</span>
            </div>
            <span class="text-[11px] text-ink-subtle">关闭不会卸载软件</span>
          </div>
          {#if simpleActiveList.length === 0}
            <div class="py-10 text-center text-[13px] text-ink-subtle">
              {#if simpleTab === 'suggest'}
                太干净了！没有发现仍在自启的后台更新器或残留项。
              {:else if query.trim()}
                没有找到正在自启且包含「{query}」的软件
              {:else}
                目前没有常用软件在开机自启
              {/if}
            </div>
          {:else}
            <div class="divide-y divide-border">
              {#each simpleActiveList as item (item.id)}
                {@render simpleRow(item)}
              {/each}
            </div>
          {/if}
        </section>
      {/if}

      <!-- Disabled Apps -->
      {#if (simpleTab === 'common' || simpleTab === 'off') && (simpleInactiveList.length > 0 || simpleTab === 'off')}
        <section class="overflow-hidden rounded-xl border border-border bg-panel">
          <div class="flex items-center justify-between border-b border-border bg-panel-alt px-4 py-2.5">
            <div class="flex items-center gap-2 text-[12.5px] font-semibold text-ink-muted">
              <span class="inline-block h-2 w-2 rounded-full bg-border-strong"></span>
              <span>已关闭开机自启</span>
              <span class="font-mono text-[11.5px] font-normal text-ink-subtle">({simpleInactiveList.length})</span>
            </div>
            <span class="text-[11px] text-ink-subtle">随时可重新打开</span>
          </div>
          {#if simpleInactiveList.length === 0}
            <div class="py-10 text-center text-[13px] text-ink-subtle">暂无已关闭的软件</div>
          {:else}
            <div class="divide-y divide-border">
              {#each simpleInactiveList as item (item.id)}
                {@render simpleRow(item)}
              {/each}
            </div>
          {/if}
        </section>
      {/if}

      <!-- Collapsible Hardware Drivers & Core System Items -->
      {#if simpleProtectedFiltered.length > 0 && simpleTab !== 'suggest'}
        <section class="overflow-hidden rounded-xl border border-border bg-panel">
          <button
            type="button"
            onclick={() => (showProtectedGroup = !showProtectedGroup)}
            class="flex w-full items-center justify-between px-4 py-3 text-left transition-colors hover:bg-panel-alt cursor-pointer"
          >
            <div class="flex items-center gap-2.5">
              {#if showProtectedGroup || query.trim()}
                <ChevronDown size={15} class="text-ink-subtle" />
              {:else}
                <ChevronRight size={15} class="text-ink-subtle" />
              {/if}
              <Shield size={15} class="text-ok" />
              <span class="text-[13px] font-semibold text-ink">
                驱动与系统组件（{simpleProtectedFiltered.length} 项）
              </span>
              <span class="rounded bg-surface px-2 py-0.5 text-[11px] text-ink-subtle">
                一般无需改动，默认收起
              </span>
            </div>
            <span class="text-[11.5px] text-ink-subtle">
              {showProtectedGroup || query.trim() ? '收起' : '展开查看'}
            </span>
          </button>

          {#if showProtectedGroup || query.trim()}
            <div class="divide-y divide-border border-t border-border">
              {#each simpleProtectedFiltered as item (item.id)}
                {@render simpleRow(item)}
              {/each}
            </div>
          {/if}
        </section>
      {/if}

      <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border bg-panel/60 px-4 py-2.5 text-[12px] text-ink-subtle">
        <span class="flex items-center gap-1.5">
          <Info size={13.5} class="text-accent shrink-0" />
          <span>部分软件还会通过 Windows 后台服务随开机运行；如需查看服务或完整注册表路径：</span>
        </span>
        <div class="flex shrink-0 items-center gap-3">
          <button
            type="button"
            onclick={() => appStore.navigate('services')}
            class="font-medium text-ink-muted hover:text-accent hover:underline cursor-pointer"
          >
            查看后台服务 →
          </button>
          <button
            type="button"
            onclick={() => void appStore.setUiMode('expert')}
            class="font-medium text-accent hover:underline cursor-pointer"
          >
            切到专业模式 →
          </button>
        </div>
      </div>
    {/if}

  <!-- ==================== EXPERT MODE ==================== -->
  {:else}
    <!-- Summary KPI Row -->
    <section class="grid grid-cols-2 gap-3 sm:grid-cols-4">
      <button
        type="button"
        onclick={() => (statusFilter = 'all')}
        class="rounded-xl border p-3.5 text-left transition-colors cursor-pointer {statusFilter === 'all'
          ? 'border-accent bg-accent-soft/60'
          : 'border-border bg-panel hover:border-border-strong'}"
      >
        <div class="text-[11.5px] text-ink-subtle">已扫描启动项</div>
        <div class="mt-1 font-mono text-[22px] font-semibold tabular-nums text-ink">
          {inventory ? inventory.totalCount : '—'}
        </div>
      </button>
      <button
        type="button"
        onclick={() => (statusFilter = 'enabled')}
        class="rounded-xl border p-3.5 text-left transition-colors cursor-pointer {statusFilter === 'enabled'
          ? 'border-ok bg-ok/10'
          : 'border-border bg-panel hover:border-border-strong'}"
      >
        <div class="text-[11.5px] text-ink-subtle">已启用</div>
        <div class="mt-1 font-mono text-[22px] font-semibold tabular-nums text-ok">
          {inventory ? inventory.enabledCount : '—'}
        </div>
      </button>
      <button
        type="button"
        onclick={() => (statusFilter = 'disabled')}
        class="rounded-xl border p-3.5 text-left transition-colors cursor-pointer {statusFilter === 'disabled'
          ? 'border-border-strong bg-panel-alt'
          : 'border-border bg-panel hover:border-border-strong'}"
      >
        <div class="text-[11.5px] text-ink-subtle">已软禁用</div>
        <div class="mt-1 font-mono text-[22px] font-semibold tabular-nums text-ink-muted">
          {inventory ? inventory.disabledCount : '—'}
        </div>
      </button>
      <button
        type="button"
        onclick={() => (statusFilter = 'broken')}
        class="rounded-xl border p-3.5 text-left transition-colors cursor-pointer {statusFilter === 'broken'
          ? 'border-danger bg-danger/10'
          : 'border-border bg-panel hover:border-border-strong'}"
      >
        <div class="text-[11.5px] text-ink-subtle">失效 / 缺失路径</div>
        <div
          class="mt-1 font-mono text-[22px] font-semibold tabular-nums {inventory && inventory.brokenCount > 0
            ? 'text-danger'
            : 'text-ink-subtle'}"
        >
          {inventory ? inventory.brokenCount : '—'}
        </div>
      </button>
    </section>

    <!-- Expert Toolbar -->
    <section class="flex flex-wrap items-center justify-between gap-2.5 rounded-xl border border-border bg-panel px-4 py-3">
      <div class="flex flex-wrap items-center gap-2">
        <div class="relative">
          <Search size={13.5} class="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-ink-subtle" />
          <input
            bind:value={query}
            type="text"
            placeholder="搜索名称、键名、路径、命令…"
            class="w-56 rounded-lg border border-border bg-surface py-1.5 pr-3 pl-8 text-[12.5px] text-ink outline-none focus:border-accent"
          />
        </div>

        <select
          bind:value={sourceFilter}
          class="rounded-lg border border-border bg-surface px-2.5 py-1.5 text-[12.5px] text-ink outline-none"
        >
          <option value="all">全部来源</option>
          <option value="reg_hkcu">注册表 · 当前用户 (HKCU)</option>
          <option value="reg_hklm">注册表 · 所有用户 (HKLM / WOW64)</option>
          <option value="folder">启动文件夹 (Startup)</option>
          <option value="scheduled_task">任务计划程序 (登录/开机)</option>
          <option value="uwp_task">UWP / MSIX 应用</option>
        </select>

        <label class="flex items-center gap-1.5 rounded-lg border border-border bg-surface px-2.5 py-1.5 text-[12px] text-ink-muted cursor-pointer select-none">
          <input
            type="checkbox"
            bind:checked={includeSystemTasks}
            onchange={() => void refresh()}
            class="h-3.5 w-3.5 accent-accent cursor-pointer"
          />
          <span>
            显示微软系统任务
            {#if inventory && !includeSystemTasks && inventory.hiddenSystemTasksCount > 0}
              （已隐藏 {inventory.hiddenSystemTasksCount}）
            {/if}
          </span>
        </label>
      </div>

      <button
        type="button"
        onclick={exportSnapshotJson}
        disabled={!inventory}
        class="flex items-center gap-1.5 rounded-lg border border-border bg-panel-alt px-2.5 py-1.5 text-[12px] font-medium text-ink-muted hover:border-border-strong hover:text-ink disabled:opacity-50 cursor-pointer"
      >
        <Download size={13.5} />
        <span>导出 JSON 快照</span>
      </button>
    </section>

    <!-- Expert Items List -->
    <section class="overflow-hidden rounded-xl border border-border bg-panel">
      <div class="flex items-center justify-between border-b border-border bg-panel-alt px-4 py-2 text-[11.5px] text-ink-subtle">
        <span>显示 {expertFilteredItems.length} 项</span>
        <span>全部修改均可在「审计与快照回滚」一键恢复</span>
      </div>

      {#if loading && !inventory}
        <div class="py-16 text-center text-[13px] text-ink-subtle">正在聚合扫描全量开机自启动来源…</div>
      {:else if expertFilteredItems.length === 0}
        <div class="py-16 text-center text-[13px] text-ink-subtle">当前筛选条件下没有匹配的开机自启动项</div>
      {:else}
        <div class="divide-y divide-border">
          {#each expertFilteredItems as item (item.id)}
            <div class="flex items-center gap-3.5 px-4 py-3 transition-colors hover:bg-panel-alt/70">
              <button
                type="button"
                role="switch"
                aria-checked={item.enabled}
                aria-label={`切换 ${item.name} 启用状态`}
                disabled={!item.canToggle || !!appStore.busyLabel}
                onclick={() => void toggleItem(item)}
                class="relative inline-flex h-5 w-9 shrink-0 items-center rounded-full transition-colors cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed {item.enabled
                  ? 'bg-accent'
                  : 'bg-border-strong'}"
              >
                <span
                  class="inline-block h-3.5 w-3.5 transform rounded-full bg-white shadow-xs transition-transform {item.enabled
                    ? 'translate-x-4.5'
                    : 'translate-x-0.5'}"
                ></span>
              </button>

              <div class="min-w-0 flex-1 space-y-0.5">
                <div class="flex flex-wrap items-center gap-1.5">
                  <span class="truncate text-[13px] font-semibold {item.enabled ? 'text-ink' : 'text-ink-subtle line-through'}">
                    {item.displayName}
                  </span>
                  {#if item.displayName !== item.name}
                    <span class="max-w-52 truncate font-mono text-[10.5px] text-ink-subtle" title={item.name}>
                      ({item.name})
                    </span>
                  {/if}
                  <span class="rounded bg-surface px-1.5 py-0.5 text-[10px] font-medium text-ink-muted ring-1 ring-border">
                    {item.sourceLabel}
                  </span>
                  {#if item.requiresElevation}
                    <span class="inline-flex items-center gap-0.5 rounded bg-warn/15 px-1.5 py-0.5 text-[10px] font-medium text-warn">
                      <Shield size={10} /> UAC
                    </span>
                  {/if}
                  {#if item.runElevated}
                    <span class="rounded bg-accent-soft px-1.5 py-0.5 text-[10px] font-medium text-accent">
                      管理员自启
                    </span>
                  {/if}
                  {#if item.delay}
                    <span class="rounded bg-accent-soft px-1.5 py-0.5 font-mono text-[10px] text-accent">
                      延迟 {item.delay}
                    </span>
                  {/if}
                  {#if !item.targetExists}
                    <span class="inline-flex items-center gap-0.5 rounded bg-danger/15 px-1.5 py-0.5 text-[10px] font-medium text-danger">
                      <AlertTriangle size={10} /> 文件缺失
                    </span>
                  {/if}
                </div>
                <div class="truncate font-mono text-[11px] text-ink-subtle select-text" title={item.command}>
                  {item.command || item.location}
                </div>
                <div class="flex flex-wrap gap-3 text-[11px] text-ink-subtle">
                  {#if item.triggerInfo}<span>触发：{item.triggerInfo}</span>{/if}
                  {#if item.publisherOrAuthor}<span>开发商：{item.publisherOrAuthor}</span>{/if}
                  <span class="font-mono opacity-80">{item.location}</span>
                </div>
              </div>

              <div class="flex shrink-0 items-center gap-1.5">
                {#if item.targetPath && item.targetExists}
                  <button
                    type="button"
                    onclick={() => void reveal(item.targetPath)}
                    title="在资源管理器中定位文件"
                    class="rounded-md border border-border bg-panel p-1.5 text-ink-subtle transition-colors hover:border-border-strong hover:text-ink cursor-pointer"
                  >
                    <FolderOpen size={13.5} />
                  </button>
                {/if}

                {#if item.canDelete}
                  {#if confirmDeleteId === item.id}
                    <button
                      type="button"
                      onclick={() => void removeItem(item)}
                      class="rounded-md bg-danger px-2 py-1 text-[11px] font-medium text-white hover:opacity-90 cursor-pointer"
                    >
                      确认删除
                    </button>
                    <button
                      type="button"
                      onclick={() => (confirmDeleteId = null)}
                      class="rounded-md border border-border bg-panel px-1.5 py-1 text-[11px] text-ink-subtle hover:text-ink cursor-pointer"
                    >
                      取消
                    </button>
                  {:else}
                    <button
                      type="button"
                      onclick={() => (confirmDeleteId = item.id)}
                      title="删除该启动项（删除前自动备份快照）"
                      class="rounded-md border border-border bg-panel p-1.5 text-ink-subtle transition-colors hover:border-danger/50 hover:text-danger cursor-pointer"
                    >
                      <Trash2 size={13.5} />
                    </button>
                  {/if}
                {/if}
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </section>
  {/if}
</div>

<!-- Add Startup Modal (Adapts language cleanly to Simple vs Expert!) -->
{#if addOpen}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="fixed inset-0 z-50 flex items-center justify-center bg-black/45 p-4 backdrop-blur-[2px]"
    onclick={(e) => {
      if (e.target === e.currentTarget) addOpen = false;
    }}
    onkeydown={(e) => {
      if (e.key === 'Escape') addOpen = false;
    }}
  >
    <div class="w-full max-w-lg rounded-xl border border-border-strong bg-panel shadow-2xl" role="dialog" aria-modal="true">
      <div class="flex items-center justify-between border-b border-border px-5 py-3.5">
        <div class="flex items-center gap-2">
          <AppWindow size={16} class="text-accent" />
          <h3 class="text-[14.5px] font-semibold text-ink">
            {isSimple ? '添加开机自动启动的软件' : '新增自定义开机自启动项'}
          </h3>
        </div>
        <button
          type="button"
          onclick={() => (addOpen = false)}
          class="rounded p-1 text-ink-subtle hover:bg-surface hover:text-ink cursor-pointer"
        >
          <X size={15} />
        </button>
      </div>
      <div class="space-y-3.5 p-5 text-[12.5px]">
        <div>
          <label class="mb-1 block font-medium text-ink" for="st-name">
            {isSimple ? '软件名称 *' : '名称 *'}
          </label>
          <input
            id="st-name"
            bind:value={newName}
            type="text"
            placeholder={isSimple ? '随便起个好记的名字，比如：微信' : '例如：MySyncTool'}
            class="w-full rounded-lg border border-border bg-surface px-3 py-1.5 text-ink outline-none focus:border-accent"
          />
        </div>
        <div>
          <label class="mb-1 block font-medium text-ink" for="st-exe">
            {isSimple ? '软件 .exe 路径 *' : '程序完整路径 *'}
          </label>
          <input
            id="st-exe"
            bind:value={newExePath}
            type="text"
            placeholder="例如：C:\Program Files\MyApp\app.exe（可右键 exe → 复制文件地址）"
            class="w-full rounded-lg border border-border bg-surface px-3 py-1.5 font-mono text-[12px] text-ink outline-none focus:border-accent"
          />
        </div>

        {#if isSimple}
          <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div>
              <label class="mb-1 block font-medium text-ink" for="st-delay-s">开机后延迟几秒启动（0=立刻）</label>
              <input
                id="st-delay-s"
                bind:value={newDelaySecs}
                type="number"
                min="0"
                max="3600"
                class="w-full rounded-lg border border-border bg-surface px-3 py-1.5 font-mono text-[12px] text-ink outline-none focus:border-accent"
              />
            </div>
            <label class="flex items-center gap-2 self-end rounded-lg border border-border bg-surface px-3 py-1.5 cursor-pointer">
              <input
                type="checkbox"
                bind:checked={newRunElevated}
                class="h-4 w-4 accent-accent cursor-pointer"
              />
              <span class="text-ink">以管理员权限静默启动</span>
            </label>
          </div>
          {#if newDelaySecs > 0 || newRunElevated}
            <p class="text-[11.5px] text-ink-subtle">
              开启延迟或管理员启动时，Windows 会弹一次确认框，由系统任务计划托管执行。
            </p>
          {/if}
        {:else}
          <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div>
              <label class="mb-1 block font-medium text-ink" for="st-args">启动参数（可选）</label>
              <input
                id="st-args"
                bind:value={newArgs}
                type="text"
                placeholder="如：--minimized"
                class="w-full rounded-lg border border-border bg-surface px-3 py-1.5 font-mono text-[12px] text-ink outline-none focus:border-accent"
              />
            </div>
            <div>
              <label class="mb-1 block font-medium text-ink" for="st-delay">延迟启动（秒）</label>
              <input
                id="st-delay"
                bind:value={newDelaySecs}
                type="number"
                min="0"
                max="3600"
                class="w-full rounded-lg border border-border bg-surface px-3 py-1.5 font-mono text-[12px] text-ink outline-none focus:border-accent"
              />
            </div>
          </div>
          <div>
            <label class="mb-1 block font-medium text-ink" for="st-wd">工作目录（仅计划任务，可选）</label>
            <input
              id="st-wd"
              bind:value={newWorkDir}
              type="text"
              placeholder="留空则使用默认目录"
              class="w-full rounded-lg border border-border bg-surface px-3 py-1.5 font-mono text-[12px] text-ink outline-none focus:border-accent"
            />
          </div>
          <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div>
              <label class="mb-1 block font-medium text-ink" for="st-target">写入方式</label>
              <select
                id="st-target"
                value={effectiveAddTarget}
                disabled={newDelaySecs > 0 || newRunElevated}
                onchange={(e) =>
                  (newTarget = e.currentTarget.value as 'hkcu_run' | 'hklm_run' | 'scheduled_task')}
                class="w-full rounded-lg border border-border bg-surface px-2.5 py-1.5 text-ink outline-none disabled:opacity-60"
              >
                <option value="hkcu_run">当前用户注册表 (无需 UAC)</option>
                <option value="hklm_run">所有用户注册表 (需 UAC)</option>
                <option value="scheduled_task">计划任务 \PCControl\Startup (需 UAC)</option>
              </select>
            </div>
            <label class="flex items-center gap-2 self-end rounded-lg border border-border bg-surface px-3 py-1.5 cursor-pointer">
              <input
                type="checkbox"
                bind:checked={newRunElevated}
                class="h-4 w-4 accent-accent cursor-pointer"
              />
              <span class="text-ink">管理员免弹窗自启</span>
            </label>
          </div>
          {#if newDelaySecs > 0 || newRunElevated}
            <p class="text-[11.5px] text-accent">
              已自动切换为「任务计划程序 (\PCControl\Startup\)」方式，以原生支持延迟启动与最高权限静默自启。
            </p>
          {/if}
        {/if}
      </div>
      <div class="flex items-center justify-end gap-2 border-t border-border bg-panel-alt px-5 py-3">
        <button
          type="button"
          onclick={() => (addOpen = false)}
          class="rounded-lg border border-border bg-panel px-3.5 py-1.5 text-[12.5px] text-ink-muted hover:text-ink cursor-pointer"
        >
          取消
        </button>
        <button
          type="button"
          onclick={() => void submitAdd()}
          disabled={!!appStore.busyLabel}
          class="rounded-lg bg-accent px-4 py-1.5 text-[12.5px] font-medium text-accent-ink hover:opacity-90 disabled:opacity-50 cursor-pointer"
        >
          确认添加
        </button>
      </div>
    </div>
  </div>
{/if}
