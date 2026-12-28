<script lang="ts">
  import { onMount } from 'svelte';
  import {
    AppWindow,
    Check,
    ChevronDown,
    ChevronRight,
    Eye,
    FilePlus2,
    FolderOpen,
    Lock,
    MousePointer2,
    Plus,
    RefreshCw,
    RotateCcw,
    Search,
    Sparkles,
    Terminal,
    Trash2,
    Wand2,
    X,
  } from 'lucide-svelte';
  import { api, formatApiError } from '../../lib/api';
  import { appStore } from '../../lib/stores/app.svelte';
  import { portal } from '../../lib/widgets';
  import type { ActionResult, ContextMenuItem, ContextMenuMode } from '../../lib/types';

  let items = $state<ContextMenuItem[]>([]);
  let loading = $state(false);
  let busyId = $state<string | null>(null);
  let batchBusy = $state(false);

  // Filters
  type CatFilter = 'all' | 'shellex' | 'filefolder' | 'bgdesktop' | 'shellnew' | 'sendto' | 'winx' | 'custom';
  type StatusFilter = 'all' | 'thirdparty' | 'recommended' | 'hidden';
  let cat = $state<CatFilter>('all');
  let statusFilter = $state<StatusFilter>('all');
  let query = $state('');

  // Visual live right-click preview
  let showPreview = $state(false);
  type PreviewScene = 'file' | 'folder' | 'background' | 'shellnew' | 'sendto';
  let previewScene = $state<PreviewScene>('file');
  let previewShift = $state(false);

  // Custom entry builder modal
  let addModalOpen = $state(false);
  let addTab = $state<'templates' | 'custom'>('templates');
  let customLabel = $state('');
  let customExe = $state('');
  let customArgs = $state('');
  let customTargets = $state<Record<'file' | 'folder' | 'background' | 'desktop', boolean>>({
    file: true,
    folder: false,
    background: false,
    desktop: false,
  });
  let customShiftOnly = $state(false);
  let showAdvancedArgs = $state(false);

  let isSimple = $derived(appStore.settings.uiMode === 'simple');

  const QUICK_TEMPLATES: {
    id: string;
    title: string;
    desc: string;
    where: string;
    icon: 'copy' | 'file' | 'term' | 'md';
  }[] = [
    {
      id: 'copy_path',
      title: '复制文件路径',
      desc: '不用按住 Shift，右键任意文件或文件夹直接把完整路径复制到剪贴板。',
      where: '右键文件 / 文件夹',
      icon: 'copy',
    },
    {
      id: 'notepad',
      title: '用记事本打开',
      desc: '右键任意未知后缀或配置文件直接用记事本打开查看，省去“打开方式”。',
      where: '右键文件',
      icon: 'file',
    },
    {
      id: 'powershell',
      title: '在此处打开 PowerShell',
      desc: '右键文件夹或空白处直接定位到当前目录打开 PowerShell。',
      where: '文件夹 / 空白处',
      icon: 'term',
    },
    {
      id: 'cmd',
      title: '在此处打开命令提示符 (CMD)',
      desc: '右键文件夹或空白处直接定位到当前目录打开传统 CMD 窗口。',
      where: '文件夹 / 空白处',
      icon: 'term',
    },
    {
      id: 'new_md',
      title: '新建 Markdown 文档 (.md)',
      desc: '把「新建 Markdown 文档」添加到右键 →「新建」子菜单中。',
      where: '新建菜单 (New)',
      icon: 'md',
    },
  ];

  // Derived statistics
  let shellexCount = $derived(items.filter((i) => i.kind === 'shellex').length);
  let shellnewCount = $derived(items.filter((i) => i.kind === 'shellnew').length);
  let customCount = $derived(items.filter((i) => i.isCustom).length);
  let hiddenCount = $derived(items.filter((i) => !i.enabled).length);
  let restorableCount = $derived(items.filter(item => item.restoreMode).length);
  let lastChange = $state<ActionResult | null>(null);

  function reportChange(res: ActionResult) {
    lastChange = res.rollbackAvailable ? res : null;
    if (!lastChange) appStore.pushToast('ok', res.message);
  }

  async function undoChange() {
    if (!lastChange || batchBusy || busyId || loading) return;
    batchBusy = true;
    try {
      if (await appStore.rollback(lastChange.auditId)) lastChange = null;
      await loadItems();
    } finally {
      batchBusy = false;
    }
  }

  let recommendedActive = $derived(items.filter((i) => i.recommendedHide && i.enabled && !i.locked));

  let catCounts = $derived({
    all: items.length,
    shellex: shellexCount,
    filefolder: items.filter((i) => i.kind === 'shell' && (i.group === 'file' || i.group === 'folder' || i.group === 'drive')).length,
    bgdesktop: items.filter((i) => i.kind === 'shell' && (i.group === 'background' || i.group === 'desktop')).length,
    shellnew: shellnewCount,
    sendto: items.filter((i) => i.kind === 'sendto').length,
    winx: items.filter((i) => i.kind === 'winx').length,
    custom: customCount,
  });

  let filtered = $derived.by(() => {
    const q = query.trim().toLowerCase();
    return items.filter((item) => {
      if (cat === 'shellex' && item.kind !== 'shellex') return false;
      if (cat === 'filefolder' && !(item.kind === 'shell' && (item.group === 'file' || item.group === 'folder' || item.group === 'drive'))) return false;
      if (cat === 'bgdesktop' && !(item.kind === 'shell' && (item.group === 'background' || item.group === 'desktop'))) return false;
      if (cat === 'shellnew' && item.kind !== 'shellnew') return false;
      if (cat === 'sendto' && item.kind !== 'sendto') return false;
      if (cat === 'winx' && item.kind !== 'winx') return false;
      if (cat === 'custom' && !item.isCustom) return false;

      if (statusFilter === 'thirdparty' && item.isSystemBuiltin) return false;
      if (statusFilter === 'recommended' && !item.recommendedHide) return false;
      if (statusFilter === 'hidden' && item.enabled) return false;

      if (!q) return true;
      return (
        item.label.toLowerCase().includes(q) ||
        item.publisher.toLowerCase().includes(q) ||
        item.friendlyDesc.toLowerCase().includes(q) ||
        item.groupLabel.toLowerCase().includes(q) ||
        item.command.toLowerCase().includes(q) ||
        item.contexts.some((c) => c.toLowerCase().includes(q))
      );
    });
  });

  let previewItems = $derived.by(() => {
    const matchesScene = (item: ContextMenuItem): boolean => {
      if (previewScene === 'shellnew') return item.kind === 'shellnew';
      if (previewScene === 'sendto') return item.kind === 'sendto';
      if (previewScene === 'file') {
        if (item.kind === 'shell') return item.group === 'file';
        if (item.kind === 'shellex') {
          return item.contexts.some((c) => c === '右键文件' || c === '文件与文件夹');
        }
        return false;
      }
      if (previewScene === 'folder') {
        if (item.kind === 'shell') return item.group === 'folder';
        if (item.kind === 'shellex') {
          return item.contexts.some((c) => c.includes('文件夹') && !c.includes('空白'));
        }
        return false;
      }
      // background / desktop
      if (item.kind === 'shell') return item.group === 'background' || item.group === 'desktop';
      if (item.kind === 'shellex') {
        return item.contexts.some((c) => c.includes('空白') || c.includes('桌面'));
      }
      return false;
    };

    return items.filter((item) => {
      if (!matchesScene(item)) return false;
      if (!item.enabled || item.mode === 'hidden') return false;
      if (item.mode === 'shift' && !previewShift) return false;
      return true;
    });
  });

  onMount(() => {
    if (!appStore.inTauri) return;
    void loadItems();
  });

  async function loadItems() {
    loading = true;
    try {
      items = await api.listContextMenuItems(true);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      loading = false;
    }
  }

  async function setItemMode(item: ContextMenuItem, mode: ContextMenuMode) {
    if (item.locked || busyId || batchBusy) return;
    if (item.mode === mode) return;
    busyId = item.id;
    try {
      const res = await api.executeAction('tweaks.context_menu.toggle', {
        id: item.id,
        label: item.label,
        mode,
      });
      reportChange(res);
      await Promise.all([loadItems(), appStore.refreshElevation(), appStore.refreshAudits()]);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      busyId = null;
    }
  }

  async function deleteCustom(item: ContextMenuItem) {
    if (!item.isCustom || (item.kind !== 'shell' && item.kind !== 'shellnew') || busyId || batchBusy) return;
    busyId = item.id;
    try {
      const res = await api.executeAction('tweaks.context_menu.custom_delete', {
        id: item.id,
        label: item.label,
      });
      reportChange(res);
      await Promise.all([loadItems(), appStore.refreshAudits()]);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      busyId = null;
    }
  }

  async function runBatchPreset(preset: 'clean_system_bloat' | 'restore_all_hidden') {
    if (batchBusy || busyId) return;
    batchBusy = true;
    try {
      const res = await api.executeAction('tweaks.context_menu.batch_preset', { preset });
      reportChange(res);
      await Promise.all([loadItems(), appStore.refreshElevation(), appStore.refreshAudits()]);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      batchBusy = false;
    }
  }

  async function applyQuickTemplate(tplId: string) {
    if (batchBusy) return;
    batchBusy = true;
    try {
      const res = await api.executeAction('tweaks.context_menu.custom_add', {
        presetTemplate: tplId,
      });
      reportChange(res);
      addModalOpen = false;
      await Promise.all([loadItems(), appStore.refreshAudits()]);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      batchBusy = false;
    }
  }

  async function submitCustomEntry() {
    if (batchBusy) return;
    const targets = (Object.entries(customTargets) as [string, boolean][])
      .filter(([, on]) => on)
      .map(([k]) => k);
    if (!customLabel.trim()) {
      appStore.pushToast('warn', '请填写在右键中显示的名称');
      return;
    }
    if (!customExe.trim()) {
      appStore.pushToast('warn', '请选择要启动的程序 (.exe)');
      return;
    }
    if (targets.length === 0) {
      appStore.pushToast('warn', '请至少勾选一个出现位置');
      return;
    }
    batchBusy = true;
    try {
      const res = await api.executeAction('tweaks.context_menu.custom_add', {
        label: customLabel.trim(),
        exePath: customExe.trim(),
        args: customArgs.trim() || undefined,
        targets,
        shiftOnly: customShiftOnly,
      });
      reportChange(res);
      addModalOpen = false;
      customLabel = '';
      customExe = '';
      customArgs = '';
      customShiftOnly = false;
      showAdvancedArgs = false;
      await Promise.all([loadItems(), appStore.refreshAudits()]);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      batchBusy = false;
    }
  }

  async function browseExe() {
    if (!appStore.inTauri) return;
    try {
      const picked = await api.pickPathDialog({
        pickFolder: false,
        title: '选择要添加到右键菜单的程序 (.exe)',
        filterLabel: '应用程序 (*.exe)',
        filterSpec: '*.exe',
      });
      if (picked) {
        customExe = picked;
        if (!customLabel.trim()) {
          const base = picked.split(/[\\/]/).pop()?.replace(/\.exe$/i, '') ?? '';
          if (base) customLabel = `用 ${base} 打开`;
        }
      }
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    }
  }

  async function restartExplorer() {
    if (!appStore.inTauri || appStore.busyLabel) return;
    appStore.busyLabel = '正在安全刷新桌面与资源管理器…';
    try {
      const res = await api.executeAction('tweaks.explorer.restart', {});
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }
</script>

<div class="space-y-4" data-qs-busy={batchBusy || busyId || lastChange || showPreview ? true : undefined}>
  <!-- Top Studio Header -->
  <section class="wd-glass-card rounded-2xl p-4 sm:p-5 space-y-3.5">
    <div class="flex flex-wrap items-start justify-between gap-3">
      <div class="space-y-1">
        <div class="flex flex-wrap items-center gap-2">
          {#if !appStore.isFocusedDetail}
            <span
              class="wd-mac-badge flex h-8 w-8 shrink-0 items-center justify-center rounded-[9px] text-white"
              style="background: linear-gradient(180deg, #818cf8 0%, #4f46e5 100%);"
            >
              <MousePointer2 size={15} />
            </span>
            <h2 class="text-[16px] font-semibold tracking-tight text-ink">完整右键菜单管家</h2>
          {/if}
          <span class="rounded-full bg-surface px-2.5 py-0.5 font-mono text-[11px] text-ink-muted ring-1 ring-border">
            共 {items.length} 项
          </span>
          {#if hiddenCount > 0}
            <span class="rounded-full bg-accent-soft px-2 py-0.5 text-[11px] font-medium text-accent">
              已隐藏 {hiddenCount} 项
            </span>
          {/if}
        </div>
        <p class="text-[12px] text-ink-muted">不常用的菜单可设为仅按住 Shift 时显示。隐藏后可随时恢复。</p>
      </div>

      <div class="flex flex-wrap items-center gap-2">
        <button
          type="button"
          onclick={() => {
            addTab = 'templates';
            addModalOpen = true;
          }}
          class="wd-btn-glass-pri inline-flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-[12px] font-medium cursor-pointer"
        >
          <Plus size={13.5} />
          <span>自定义添加到右键</span>
        </button>
        <button
          type="button"
          onclick={() => (showPreview = !showPreview)}
          class="inline-flex items-center gap-1.5 rounded-full border px-3 py-1.5 text-[12px] font-medium transition-colors cursor-pointer {showPreview
            ? 'border-accent bg-accent-soft text-accent'
            : 'border-border bg-panel-alt text-ink-muted hover:border-border-strong hover:text-ink'}"
        >
          <Eye size={13} />
          <span>{showPreview ? '关闭右键预览' : '右键效果预览'}</span>
        </button>
        <button
          type="button"
          onclick={() => void restartExplorer()}
          disabled={!appStore.inTauri || !!appStore.busyLabel}
          title="屏蔽 COM 插件后如果旧文件夹窗口未更新，点此安全刷新桌面立即生效（不关闭已打开软件）"
          class="inline-flex items-center gap-1.5 rounded-full border border-border bg-panel-alt px-3 py-1.5 text-[12px] font-medium text-ink hover:border-border-strong disabled:opacity-45 cursor-pointer"
        >
          <RotateCcw size={12.5} />
          <span>刷新桌面生效</span>
        </button>
        <button
          type="button"
          onclick={() => void loadItems()}
          disabled={loading || !appStore.inTauri}
          title="重新扫描全部右键菜单项"
          class="flex h-8 w-8 items-center justify-center rounded-full border border-border bg-panel-alt text-ink-muted hover:border-border-strong hover:text-ink disabled:opacity-45 cursor-pointer"
        >
          <RefreshCw size={13.5} class={loading ? 'animate-spin' : ''} />
        </button>
      </div>
    </div>

    {#if lastChange}
      <div role="status" class="flex flex-wrap items-center justify-between gap-3 rounded-xl bg-accent-soft px-4 py-3 text-[13px]">
        <span class="min-w-0 flex-1 text-ink">{lastChange.message}</span>
        <button type="button" class="inline-flex items-center gap-2 rounded-lg bg-panel px-3 py-1.5 font-medium text-accent cursor-pointer disabled:opacity-50"
          disabled={batchBusy || !!busyId || loading} onclick={undoChange}>
          <RotateCcw size={14} />撤销上次调整
        </button>
      </div>
    {/if}
    {#if recommendedActive.length > 0 || restorableCount > 0}
      <div class="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-accent/25 bg-accent-soft/45 px-3.5 py-2.5 text-[12px]">
        <div class="flex min-w-0 flex-1 items-start gap-2">
          <Sparkles size={15} class="mt-0.5 shrink-0 text-accent" />
          <div class="min-w-0">
            {#if recommendedActive.length > 0}
              <span class="font-medium text-ink">
                建议精简 {recommendedActive.length} 项
              </span>
              <span class="text-ink-muted">
                {recommendedActive
                  .slice(0, 4)
                  .map((i) => i.label)
                  .join('、')}{recommendedActive.length > 4 ? ` 等 ${recommendedActive.length} 项` : ''}
              </span>
            {:else}
              <span class="font-medium text-ink">
                可恢复之前由 WinDeck 隐藏的菜单项。
              </span>
            {/if}
          </div>
        </div>
        <div class="flex shrink-0 items-center gap-2">
          {#if recommendedActive.length > 0}
            <button
              type="button"
              onclick={() => void runBatchPreset('clean_system_bloat')}
              disabled={batchBusy || !appStore.inTauri}
              class="inline-flex items-center gap-1 rounded-lg bg-accent px-3 py-1 text-[11.5px] font-medium text-accent-ink hover:opacity-90 disabled:opacity-45 cursor-pointer"
            >
              <Wand2 size={12} />
              <span>隐藏建议项 ({recommendedActive.length})</span>
            </button>
          {/if}
          {#if restorableCount > 0}
            <button
              type="button"
              onclick={() => void runBatchPreset('restore_all_hidden')}
              disabled={batchBusy || !appStore.inTauri}
              title="仅恢复由 WinDeck 隐藏的右键项，不会改动系统默认隐藏或组策略屏蔽项"
              class="inline-flex items-center gap-1 rounded-lg border border-border bg-panel px-2.5 py-1 text-[11.5px] font-medium text-ink-muted hover:text-ink disabled:opacity-45 cursor-pointer"
            >
              <RotateCcw size={11.5} />
              <span>恢复 WinDeck 隐藏项 ({restorableCount})</span>
            </button>
          {/if}
        </div>
      </div>
    {/if}
  </section>

  <!-- Main Workspace (Optional Split with Visual Right-Click Menu Preview) -->
  <div class="grid gap-4 {showPreview ? 'lg:grid-cols-[minmax(0,1fr)_280px]' : ''}">
    <div class="min-w-0 space-y-3">
      <!-- Category Pills + Status Filter + Search -->
      <div class="space-y-2.5">
        <div class="flex flex-wrap gap-1.5">
          {#each [
            { id: 'all', label: '全部', count: catCounts.all },
            { id: 'shellex', label: '扩展插件 (COM)', count: catCounts.shellex },
            { id: 'filefolder', label: '文件与文件夹', count: catCounts.filefolder },
            { id: 'bgdesktop', label: '空白处与桌面', count: catCounts.bgdesktop },
            { id: 'shellnew', label: '新建菜单', count: catCounts.shellnew },
            { id: 'sendto', label: '发送到', count: catCounts.sendto },
            { id: 'winx', label: 'Win+X', count: catCounts.winx },
            ...(customCount > 0 ? [{ id: 'custom', label: '我的自定义', count: catCounts.custom }] : []),
          ] as tab}
            <button
              type="button"
              onclick={() => (cat = tab.id as CatFilter)}
              class="inline-flex items-center gap-1.5 rounded-full border px-3 py-1 text-[12px] font-medium transition-colors cursor-pointer {cat === tab.id
                ? 'border-accent bg-accent-soft text-accent'
                : 'border-border bg-panel/80 text-ink-muted hover:border-border-strong hover:text-ink'}"
            >
              <span>{tab.label}</span>
              <span class="font-mono text-[10.5px] opacity-75">{tab.count}</span>
            </button>
          {/each}
        </div>

        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="wd-seg inline-flex items-center rounded-lg p-0.5 text-[11.5px]">
            {#each [
              { id: 'all', label: '全部来源' },
              { id: 'thirdparty', label: '仅第三方软件' },
              { id: 'recommended', label: '建议精简' },
              { id: 'hidden', label: `已隐藏 (${hiddenCount})` },
            ] as f}
              <button
                type="button"
                onclick={() => (statusFilter = f.id as StatusFilter)}
                class="rounded-md px-2.5 py-1 font-medium cursor-pointer {statusFilter === f.id
                  ? 'wd-seg-active text-ink'
                  : 'text-ink-subtle hover:text-ink'}"
              >
                {f.label}
              </button>
            {/each}
          </div>

          <div class="relative min-w-[200px] flex-1 sm:max-w-[260px]">
            <Search size={13} class="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-ink-subtle" />
            <input
              bind:value={query}
              type="text"
              placeholder="搜索软件名或菜单名称…"
              class="w-full rounded-lg border border-border bg-panel/80 py-1.5 pr-3 pl-8 text-[12px] text-ink outline-none focus:border-accent"
            />
          </div>
        </div>
      </div>

      <!-- Item List -->
      {#if loading && items.length === 0}
        <div class="wd-glass-card rounded-2xl py-12 text-center text-[13px] text-ink-subtle">
          正在扫描常规右键、COM 扩展插件、「新建」模板、发送到与 Win+X…
        </div>
      {:else if filtered.length === 0}
        <div class="wd-glass-card rounded-2xl border-dashed py-12 text-center text-[13px] text-ink-subtle">
          当前筛选下没有匹配的右键菜单项。
        </div>
      {:else}
        <div class="wd-glass-card overflow-hidden rounded-2xl divide-y divide-border">
          {#each filtered as item (item.id)}
            {@const isBusy = busyId === item.id || batchBusy}
            <div
              class="flex flex-wrap items-center justify-between gap-3 px-4 py-3 transition-colors hover:bg-panel-alt/55 {!item.enabled
                ? 'opacity-65 bg-surface/25'
                : ''}"
            >
              <div class="min-w-0 flex-1 space-y-1">
                <div class="flex flex-wrap items-center gap-1.5">
                  <span class="text-[13.5px] font-semibold text-ink">{item.label}</span>
                  {#if item.isCustom}
                    <span class="rounded-full bg-accent-soft px-2 py-0.5 text-[10px] font-medium text-accent">
                      我的自定义
                    </span>
                  {/if}
                  {#if item.publisher && !item.isCustom}
                    <span class="rounded-full bg-surface px-2 py-0.5 text-[10px] font-medium text-ink-muted ring-1 ring-border">
                      {item.publisher}
                    </span>
                  {/if}
                  {#if item.recommendedHide && item.enabled}
                    <span class="rounded-full bg-warn/15 px-2 py-0.5 text-[10px] font-medium text-warn">
                      建议精简
                    </span>
                  {/if}
                  {#if item.mode === 'shift'}
                    <span class="rounded-full bg-accent-soft px-2 py-0.5 text-[10px] font-medium text-accent">
                      仅 Shift+右键
                    </span>
                  {/if}
                  {#each item.contexts.slice(0, 3) as ctx}
                    <span class="rounded bg-panel-alt px-1.5 py-0.5 text-[10px] text-ink-subtle">
                      {ctx}
                    </span>
                  {/each}
                  {#if item.contexts.length > 3}
                    <span class="rounded bg-panel-alt px-1.5 py-0.5 text-[10px] text-ink-subtle">
                      +{item.contexts.length - 3}
                    </span>
                  {/if}
                </div>

                <p class="text-[12px] text-ink-subtle leading-relaxed">{item.friendlyDesc}</p>

                {#if !isSimple && (item.command || item.clsid)}
                  <div class="truncate font-mono text-[10.5px] text-ink-subtle/85">
                    {item.clsid ? `${item.clsid} · ` : ''}{item.command || item.location}
                  </div>
                {/if}
              </div>

              <!-- Right Controls -->
              <div class="flex shrink-0 items-center gap-2">
                {#if item.locked}
                  <span
                    title="系统核心基础右键项，已加锁防止误关"
                    class="inline-flex items-center gap-1 rounded-full bg-surface px-2.5 py-1 text-[11px] text-ink-subtle ring-1 ring-border"
                  >
                    <Lock size={11} />
                    <span>核心保护</span>
                  </span>
                {:else if item.supportsShift}
                  <!-- 3-State Segmented Switch: Visible / Shift+Right-Click / Hidden -->
                  <div
                    class="wd-seg inline-flex items-center rounded-lg p-0.5 text-[11px]"
                    role="group"
                    aria-label={`${item.label}显示模式`}
                  >
                    <button
                      type="button"
                      disabled={isBusy || !appStore.inTauri}
                      onclick={() => void setItemMode(item, 'visible')}
                      class="rounded-[6px] px-2 py-1 font-medium cursor-pointer disabled:opacity-45 {item.mode === 'visible'
                        ? 'bg-ok text-white shadow-2xs'
                        : 'text-ink-subtle hover:text-ink'}"
                    >
                      显示
                    </button>
                    <button
                      type="button"
                      disabled={isBusy || !appStore.inTauri}
                      onclick={() => void setItemMode(item, 'shift')}
                      title="平时右键隐藏，按住键盘 Shift 再点右键时才出现"
                      class="rounded-[6px] px-2 py-1 font-medium cursor-pointer disabled:opacity-45 {item.mode === 'shift'
                        ? 'bg-accent text-accent-ink shadow-2xs'
                        : 'text-ink-subtle hover:text-ink'}"
                    >
                      Shift+右键
                    </button>
                    <button
                      type="button"
                      disabled={isBusy || !appStore.inTauri}
                      onclick={() => void setItemMode(item, 'hidden')}
                      class="rounded-[6px] px-2 py-1 font-medium cursor-pointer disabled:opacity-45 {item.mode === 'hidden'
                        ? 'bg-danger/85 text-white shadow-2xs'
                        : 'text-ink-subtle hover:text-ink'}"
                    >
                      隐藏
                    </button>
                  </div>
                {:else}
                  <!-- Clean 2-State Switch for COM ShellEx / ShellNew / SendTo / WinX -->
                  <button
                    type="button"
                    role="switch"
                    aria-checked={item.enabled}
                    aria-label={`开关 ${item.label}`}
                    disabled={isBusy || !appStore.inTauri}
                    onclick={() => void setItemMode(item, item.enabled ? 'hidden' : 'visible')}
                    class="relative inline-flex h-[22px] w-[38px] shrink-0 items-center rounded-full p-[2px] transition-colors cursor-pointer disabled:opacity-45 {item.enabled
                      ? 'bg-ok'
                      : 'bg-border-strong/80 hover:bg-border-strong'}"
                  >
                    <span
                      class="h-[18px] w-[18px] rounded-full bg-white shadow-xs transition-transform {item.enabled
                        ? 'translate-x-[16px]'
                        : 'translate-x-0'}"
                    ></span>
                  </button>
                {/if}

                {#if item.isCustom && (item.kind === 'shell' || item.kind === 'shellnew')}
                  <button
                    type="button"
                    disabled={isBusy || !appStore.inTauri}
                    onclick={() => void deleteCustom(item)}
                    title="删除此自定义右键项"
                    class="rounded-lg p-1.5 text-ink-subtle hover:bg-danger/10 hover:text-danger disabled:opacity-40 cursor-pointer"
                  >
                    <Trash2 size={13.5} />
                  </button>
                {/if}
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </div>

    <!-- Live Simulated Windows Right-Click Menu Preview -->
    {#if showPreview}
      <aside class="space-y-3">
        <div class="wd-glass-card sticky top-2 rounded-2xl p-3.5 space-y-3">
          <div class="flex items-center justify-between">
            <span class="text-[12.5px] font-semibold text-ink">右键效果预览</span>
            <label class="inline-flex items-center gap-1.5 text-[11px] text-ink-muted cursor-pointer">
              <input type="checkbox" bind:checked={previewShift} class="h-3.5 w-3.5 accent-accent" />
              <span>按住 Shift</span>
            </label>
          </div>

          <div class="flex flex-wrap gap-1">
            {#each [
              { id: 'file', label: '文件' },
              { id: 'folder', label: '文件夹' },
              { id: 'background', label: '空白处' },
              { id: 'shellnew', label: '新建' },
              { id: 'sendto', label: '发送到' },
            ] as sc}
              <button
                type="button"
                onclick={() => (previewScene = sc.id as PreviewScene)}
                class="rounded-md px-2 py-1 text-[11px] font-medium cursor-pointer {previewScene === sc.id
                  ? 'bg-accent text-accent-ink'
                  : 'bg-panel-alt text-ink-subtle hover:text-ink'}"
              >
                {sc.label}
              </button>
            {/each}
          </div>

          <!-- Mock Windows Context Menu Window -->
          <div class="rounded-xl border border-border-strong bg-panel p-1.5 shadow-lg space-y-0.5 text-[12px]">
            {#if previewScene === 'file' || previewScene === 'folder'}
              <div class="rounded-md px-2.5 py-1.5 text-ink-subtle">打开 / 复制 / 剪切 / 重命名 / 删除…</div>
              <div class="my-1 border-t border-border"></div>
            {:else if previewScene === 'background'}
              <div class="rounded-md px-2.5 py-1.5 text-ink-subtle">查看 / 排序方式 / 刷新…</div>
              <div class="my-1 border-t border-border"></div>
            {:else if previewScene === 'shellnew'}
              <div class="rounded-md px-2.5 py-1.5 font-medium text-ink">文件夹</div>
              <div class="rounded-md px-2.5 py-1.5 font-medium text-ink">快捷方式</div>
              <div class="my-1 border-t border-border"></div>
            {/if}

            {#if previewItems.length === 0}
              <div class="px-2.5 py-4 text-center text-[11.5px] text-ink-subtle">
                当前场景非常干净，无额外附加项
              </div>
            {:else}
              <div class="max-h-[360px] space-y-0.5 overflow-y-auto">
                {#each previewItems as p (p.id)}
                  <div class="flex items-center justify-between gap-2 rounded-md px-2.5 py-1.5 hover:bg-accent-soft/60">
                    <span class="truncate text-ink">{p.label}</span>
                    {#if p.mode === 'shift'}
                      <span class="shrink-0 rounded bg-accent-soft px-1 text-[9.5px] font-mono text-accent">Shift</span>
                    {:else if p.isCustom}
                      <span class="shrink-0 rounded bg-ok/15 px-1 text-[9.5px] text-ok">自建</span>
                    {/if}
                  </div>
                {/each}
              </div>
            {/if}

            {#if previewScene === 'file' || previewScene === 'folder' || previewScene === 'background'}
              <div class="my-1 border-t border-border"></div>
              <div class="rounded-md px-2.5 py-1.5 text-ink-subtle">属性</div>
            {/if}
          </div>

          <p class="text-[11px] text-ink-subtle leading-relaxed">
            实时反映当前生效的 {previewItems.length} 个附加项；在左侧点击「隐藏」或「Shift+右键」，右侧预览会立刻同步变化。
          </p>
        </div>
      </aside>
    {/if}
  </div>
</div>

<!-- Custom Right-Click Entry Builder Modal -->
{#if addModalOpen}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    use:portal
    class="fixed inset-0 z-50 flex items-center justify-center bg-black/48 p-4 backdrop-blur-sm"
    onclick={(e) => {
      if (e.target === e.currentTarget) addModalOpen = false;
    }}
    onkeydown={(e) => {
      if (e.key === 'Escape') addModalOpen = false;
    }}
  >
    <div
      class="dialog-in flex max-h-[84vh] w-full max-w-lg flex-col overflow-hidden rounded-2xl border border-border-strong shadow-2xl"
      style="background-color: var(--bg-solid);"
      role="dialog"
      aria-modal="true"
      aria-label="自定义添加到右键菜单"
    >
      <div class="flex items-center justify-between border-b border-border px-5 py-3.5">
        <div>
          <h3 class="text-[15px] font-semibold text-ink">自定义添加到右键菜单</h3>
          <p class="text-[11.5px] text-ink-subtle">写入当前用户配置，无需管理员权限、不破坏系统，随时可删除。</p>
        </div>
        <button
          type="button"
          onclick={() => (addModalOpen = false)}
          class="rounded-md p-1 text-ink-subtle hover:bg-panel-alt hover:text-ink cursor-pointer"
        >
          <X size={15} />
        </button>
      </div>

      <!-- Mode Switch Tabs -->
      <div class="border-b border-border px-5 py-2.5">
        <div class="wd-seg grid grid-cols-2 rounded-xl p-0.5 text-[12.5px]">
          <button
            type="button"
            onclick={() => (addTab = 'templates')}
            class="rounded-[9px] py-1.5 font-medium cursor-pointer {addTab === 'templates'
              ? 'wd-seg-active text-ink'
              : 'text-ink-subtle hover:text-ink'}"
          >
            常用快捷模板（一键添加）
          </button>
          <button
            type="button"
            onclick={() => (addTab = 'custom')}
            class="rounded-[9px] py-1.5 font-medium cursor-pointer {addTab === 'custom'
              ? 'wd-seg-active text-ink'
              : 'text-ink-subtle hover:text-ink'}"
          >
            任意程序 / 绿色工具
          </button>
        </div>
      </div>

      <div class="flex-1 overflow-y-auto p-5">
        {#if addTab === 'templates'}
          <div class="space-y-2.5">
            {#each QUICK_TEMPLATES as tpl (tpl.id)}
              <div class="flex items-center justify-between gap-3 rounded-xl border border-border bg-panel/70 px-3.5 py-3">
                <div class="flex min-w-0 flex-1 items-start gap-3">
                  <span class="mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-accent-soft text-accent">
                    {#if tpl.icon === 'term'}
                      <Terminal size={15} />
                    {:else if tpl.icon === 'md'}
                      <FilePlus2 size={15} />
                    {:else}
                      <AppWindow size={15} />
                    {/if}
                  </span>
                  <div class="min-w-0">
                    <div class="flex flex-wrap items-center gap-1.5">
                      <span class="text-[13px] font-semibold text-ink">{tpl.title}</span>
                      <span class="rounded bg-surface px-1.5 py-0.5 text-[10px] text-ink-subtle">{tpl.where}</span>
                    </div>
                    <p class="mt-0.5 text-[11.5px] text-ink-subtle">{tpl.desc}</p>
                  </div>
                </div>
                <button
                  type="button"
                  disabled={batchBusy || !appStore.inTauri}
                  onclick={() => void applyQuickTemplate(tpl.id)}
                  class="shrink-0 rounded-lg bg-accent px-3 py-1.5 text-[12px] font-medium text-accent-ink hover:opacity-90 disabled:opacity-45 cursor-pointer"
                >
                  添加
                </button>
              </div>
            {/each}
          </div>
        {:else}
          <div class="space-y-4 text-[12.5px]">
            {#if appStore.externalTools.length > 0}
              <div class="space-y-1.5">
                <div class="text-[11.5px] font-medium text-ink-muted">从我的绿色工具箱一键填入：</div>
                <div class="flex flex-wrap gap-1.5">
                  {#each appStore.externalTools.slice(0, 8) as tool (tool.id)}
                    <button
                      type="button"
                      onclick={() => {
                        customLabel = `用 ${tool.name} 打开`;
                        customExe = tool.exePath;
                      }}
                      class="rounded-full border border-border bg-panel-alt px-2.5 py-1 text-[11.5px] text-ink hover:border-accent/50 hover:text-accent cursor-pointer"
                    >
                      {tool.name}
                    </button>
                  {/each}
                </div>
              </div>
            {/if}

            <div class="space-y-1.5">
              <label for="ctx-custom-label" class="block font-medium text-ink">右键显示的菜单名称 *</label>
              <input
                id="ctx-custom-label"
                bind:value={customLabel}
                maxlength="48"
                placeholder="例如：用 VS Code 打开 / 用 PotPlayer 播放"
                class="w-full rounded-lg border border-border bg-panel-alt px-3 py-2 text-ink outline-none focus:border-accent"
              />
            </div>

            <div class="space-y-1.5">
              <label for="ctx-custom-exe" class="block font-medium text-ink">要启动的程序 (.exe) *</label>
              <div class="flex gap-2">
                <input
                  id="ctx-custom-exe"
                  bind:value={customExe}
                  placeholder="点击右侧按钮选择电脑上的 .exe 程序"
                  class="flex-1 rounded-lg border border-border bg-panel-alt px-3 py-2 font-mono text-[12px] text-ink outline-none focus:border-accent"
                />
                <button
                  type="button"
                  onclick={() => void browseExe()}
                  disabled={!appStore.inTauri}
                  class="inline-flex shrink-0 items-center gap-1.5 rounded-lg border border-border bg-panel px-3 py-2 text-[12px] font-medium text-ink hover:border-accent/50 cursor-pointer"
                >
                  <FolderOpen size={13.5} />
                  <span>选择程序</span>
                </button>
              </div>
            </div>

            <div class="space-y-2">
              <div class="font-medium text-ink">出现在哪些右键场景 *</div>
              <div class="grid grid-cols-2 gap-2">
                {#each [
                  { id: 'file', label: '右键文件', desc: '选中任意文件时' },
                  { id: 'folder', label: '右键文件夹', desc: '选中文件夹图标时' },
                  { id: 'background', label: '文件夹空白处', desc: '在目录内右键空白' },
                  { id: 'desktop', label: '桌面空白处', desc: '在桌面右键空白' },
                ] as loc}
                  {@const checked = customTargets[loc.id as keyof typeof customTargets]}
                  <button
                    type="button"
                    onclick={() => {
                      customTargets = {
                        ...customTargets,
                        [loc.id]: !checked,
                      };
                    }}
                    class="flex items-center justify-between rounded-xl border px-3 py-2 text-left transition-colors cursor-pointer {checked
                      ? 'border-accent bg-accent-soft/70 text-ink'
                      : 'border-border bg-panel-alt/60 text-ink-muted hover:border-border-strong'}"
                  >
                    <div>
                      <div class="text-[12.5px] font-medium">{loc.label}</div>
                      <div class="text-[10.5px] text-ink-subtle">{loc.desc}</div>
                    </div>
                    <span
                      class="flex h-4.5 w-4.5 items-center justify-center rounded-md border {checked
                        ? 'border-accent bg-accent text-white'
                        : 'border-border-strong bg-panel'}"
                    >
                      {#if checked}<Check size={11} />{/if}
                    </span>
                  </button>
                {/each}
              </div>
            </div>

            <label class="flex items-center gap-2 text-[12px] text-ink-muted cursor-pointer">
              <input type="checkbox" bind:checked={customShiftOnly} class="h-3.5 w-3.5 accent-accent" />
              <span>仅按住 Shift + 右键才显示（保持平时菜单极简）</span>
            </label>

            <div>
              <button
                type="button"
                onclick={() => (showAdvancedArgs = !showAdvancedArgs)}
                class="inline-flex items-center gap-1 text-[11.5px] text-ink-subtle hover:text-ink cursor-pointer"
              >
                {#if showAdvancedArgs}<ChevronDown size={12.5} />{:else}<ChevronRight size={12.5} />{/if}
                <span>自定义启动参数（可选，留空自动传入选中文件路径）</span>
              </button>
              {#if showAdvancedArgs}
                <input
                  bind:value={customArgs}
                  placeholder='默认文件/文件夹传 "%1"，空白处传 "%V."'
                  class="mt-1.5 w-full rounded-lg border border-border bg-panel-alt px-3 py-1.5 font-mono text-[12px] text-ink outline-none focus:border-accent"
                />
              {/if}
            </div>
          </div>
        {/if}
      </div>

      {#if addTab === 'custom'}
        <div class="flex justify-end gap-2 border-t border-border bg-panel-alt px-5 py-3">
          <button
            type="button"
            onclick={() => (addModalOpen = false)}
            class="rounded-full border border-border px-3.5 py-1.5 text-[12px] text-ink-muted hover:text-ink cursor-pointer"
          >
            取消
          </button>
          <button
            type="button"
            disabled={batchBusy || !appStore.inTauri}
            onclick={() => void submitCustomEntry()}
            class="wd-btn-glass-pri rounded-full px-4 py-1.5 text-[12px] font-medium disabled:opacity-45 cursor-pointer"
          >
            添加到右键菜单
          </button>
        </div>
      {/if}
    </div>
  </div>
{/if}
