<script lang="ts">
  import {
    ArrowDown,
    ArrowUp,
    BarChart3,
    BatteryFull,
    CalendarDays,
    CloudSun,
    Box,
    Check,
    Cpu,
    Crosshair,
    Eye,
    EyeOff,
    FolderOpen,
    HardDrive,
    HousePlug,
    LayoutGrid,
    Layers,
    Pipette,
    Plus,
    Power,
    RotateCcw,
    Search,
    Star,
    StickyNote,
    Terminal,
    Trash2,
    X,
  } from 'lucide-svelte';
  import ModuleIcon from '../ModuleIcon.svelte';
  import { api, formatApiError } from '../../lib/api';
  import { MODULES, SUB_TOOL_SHORTCUTS } from '../../lib/catalog';
  import { appStore } from '../../lib/stores/app.svelte';
  import WeatherAdd from './WeatherAdd.svelte';
  import {
    DASHBOARD_SECTIONS,
    exeFileName,
    LIVE_WIDGET_CATALOG,
    NATIVE_TOOL_CATALOG,
    portal,
    resolveAccentPalette,
    toolGlyph,
  } from '../../lib/widgets';
  import type {
    DashboardSectionId,
    DashboardWidgetKind,
    ExternalToolEntry,
  } from '../../lib/types';
  import type { WidgetGalleryTab } from './DashboardWidgetsSection.svelte';

  interface Props {
    open: boolean;
    initialTab?: WidgetGalleryTab;
    openAddToolInitially?: boolean;
    onClose: () => void;
    onEnterEditMode: () => void;
  }

  let {
    open,
    initialTab = 'external',
    openAddToolInitially = false,
    onClose,
    onEnterEditMode,
  }: Props = $props();

  let tab = $state<WidgetGalleryTab>('external');
  let query = $state('');
  let showQuickAddTool = $state(false);
  let confirmClearAll = $state(false);

  // Inline quick-add external green tool form
  let newToolPath = $state('');
  let newToolName = $state('');
  let newToolCat = $state('常用工具');
  let newToolDesc = $state('');
  let newToolAdmin = $state(false);
  let savingTool = $state(false);

  $effect(() => {
    if (open) {
      tab = initialTab;
      query = '';
      confirmClearAll = false;
      showQuickAddTool = openAddToolInitially;
      if (appStore.inTauri) {
        void appStore.refreshExternalTools();
      }
    }
  });

  let isDark = $derived(appStore.resolvedTheme === 'dark');
  let isWarm = $derived(isDark && appStore.settings.glassTint === 'warm');
  let widgets = $derived(appStore.dashboardLayout.widgets);
  let layout = $derived(appStore.dashboardLayout);
  let extTools = $derived(appStore.externalTools);

  let extCategories = $derived.by(() => {
    const set = new Set<string>();
    for (const t of extTools) {
      if (t.category.trim()) set.add(t.category.trim());
    }
    return Array.from(set);
  });

  let filteredExtTools = $derived.by(() => {
    const q = query.trim().toLowerCase();
    if (!q) return extTools;
    return extTools.filter(
      (t) =>
        t.name.toLowerCase().includes(q) ||
        t.category.toLowerCase().includes(q) ||
        t.description.toLowerCase().includes(q) ||
        t.exePath.toLowerCase().includes(q),
    );
  });

  let filteredSubTools = $derived.by(() => {
    const q = query.trim().toLowerCase();
    if (!q) return SUB_TOOL_SHORTCUTS;
    return SUB_TOOL_SHORTCUTS.filter(
      (s) =>
        s.label.toLowerCase().includes(q) ||
        s.desc.toLowerCase().includes(q) ||
        s.keywords.some((k) => k.toLowerCase().includes(q)),
    );
  });

  let filteredModules = $derived.by(() => {
    const base = MODULES.filter((m) => m.id !== 'overview');
    const q = query.trim().toLowerCase();
    if (!q) return base;
    return base.filter(
      (m) =>
        m.label.toLowerCase().includes(q) ||
        m.shortDesc.toLowerCase().includes(q) ||
        m.keywords.some((k) => k.toLowerCase().includes(q)),
    );
  });

  let filteredNativeTools = $derived.by(() => {
    const q = query.trim().toLowerCase();
    if (!q) return NATIVE_TOOL_CATALOG;
    return NATIVE_TOOL_CATALOG.filter(
      (n) =>
        n.label.toLowerCase().includes(q) ||
        n.cmd.toLowerCase().includes(q) ||
        n.desc.toLowerCase().includes(q),
    );
  });

  function findWidget(kind: DashboardWidgetKind, target = '') {
    // The weather card stores the chosen city in its target and stays a singleton.
    return widgets.find((w) => w.kind === kind && (kind === 'weather' || w.target === target));
  }

  async function toggleSingletonWidget(input: {
    kind: DashboardWidgetKind;
    target?: string;
    size?: 'sm' | 'md' | 'lg';
    accent?: 'auto' | 'blue' | 'green' | 'purple' | 'amber' | 'teal' | 'rose';
    label: string;
  }) {
    const target = (input.target ?? '').trim();
    const existing = findWidget(input.kind, target);
    if (existing) {
      await appStore.removeDashboardWidget(existing.id, input.label);
    } else {
      await appStore.addDashboardWidget({
        kind: input.kind,
        target,
        size: input.size ?? 'sm',
        accent: input.accent ?? 'auto',
        toastLabel: input.label,
      });
    }
  }

  async function pickNewToolExe() {
    if (!appStore.inTauri) return;
    try {
      const picked = await api.pickPathDialog({
        pickFolder: false,
        title: '选择要收录并固定到首页的绿色工具',
        filterLabel: '可执行程序 (*.exe;*.bat;*.cmd;*.msc)',
        filterSpec: '*.exe;*.bat;*.cmd;*.msc',
      });
      if (picked) {
        newToolPath = picked;
        const meta = await api.inspectExeMeta(picked);
        if (!newToolName.trim()) newToolName = meta.suggestedName;
        if (!newToolDesc.trim()) newToolDesc = meta.description;
      }
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    }
  }

  async function saveAndPinNewTool() {
    if (!newToolName.trim() || !newToolPath.trim() || savingTool) return;
    savingTool = true;
    try {
      const res = await api.executeAction('toolbox.ext_tool.save', {
        id: '',
        name: newToolName.trim(),
        category: newToolCat.trim() || '常用工具',
        description: newToolDesc.trim(),
        exePath: newToolPath.trim(),
        args: '',
        workingDir: '',
        runAsAdmin: newToolAdmin,
      });
      await appStore.refreshExternalTools();
      const afterObj = (res.after ?? {}) as { id?: string; name?: string };
      const createdId = afterObj.id;
      const createdName = afterObj.name || newToolName.trim();
      if (createdId) {
        await appStore.addDashboardWidget({
          kind: 'ext_tool',
          target: createdId,
          size: 'sm',
          accent: 'auto',
        });
        appStore.pushToast('ok', `已收录「${createdName}」并固定到首页`);
      } else {
        appStore.pushToast('ok', res.message);
      }
      newToolPath = '';
      newToolName = '';
      newToolDesc = '';
      newToolAdmin = false;
      showQuickAddTool = false;
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      savingTool = false;
    }
  }

  async function pinAllExtToolsIndividually() {
    let added = 0;
    const cur = [...appStore.dashboardLayout.widgets];
    for (const t of extTools) {
      if (cur.length >= 48) break;
      if (cur.some((w) => w.kind === 'ext_tool' && w.target === t.id)) continue;
      cur.push({
        id: `dw_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 8)}_${added}`,
        kind: 'ext_tool',
        target: t.id,
        size: 'sm',
        accent: 'auto',
        customTitle: null,
        noteText: null,
      });
      added += 1;
    }
    if (added === 0) {
      appStore.pushToast('info', '已收录的绿色工具都已在首页');
      return;
    }
    const hiddenSections = appStore.dashboardLayout.hiddenSections.filter((s) => s !== 'widgets');
    const ok = await appStore.saveDashboardLayout(
      { ...appStore.dashboardLayout, hiddenSections, widgets: cur },
      true,
    );
    if (ok) appStore.pushToast('ok', `已将 ${added} 个绿色工具固定为首页卡片`);
  }

  function sectionMeta(id: DashboardSectionId) {
    return DASHBOARD_SECTIONS.find((s) => s.id === id) ?? { id, label: id, desc: '' };
  }

  function sizeLabel(size: 'sm' | 'md' | 'lg'): string {
    return size === 'lg' ? '宽卡' : size === 'md' ? '中卡' : '小卡';
  }

  function toolPal(t: ExternalToolEntry) {
    return resolveAccentPalette('auto', t.name, { isWarm, isDark });
  }

  const tabs: { id: WidgetGalleryTab; label: string }[] = [
    { id: 'external', label: '绿色工具' },
    { id: 'live', label: '实时组件' },
    { id: 'shortcuts', label: '功能直达' },
    { id: 'native', label: '系统工具' },
    { id: 'layout', label: '区块布局' },
  ];
</script>

<svelte:window
  onkeydown={(e) => {
    if (open && e.key === 'Escape') onClose();
  }}
/>

{#if open}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div
    use:portal
    class="fixed inset-0 z-50 flex items-center justify-center bg-black/52 p-4 backdrop-blur-sm"
    onclick={(e) => {
      if (e.target === e.currentTarget) onClose();
    }}
  >
    <div
      class="dialog-in flex max-h-[84vh] w-full max-w-[680px] flex-col overflow-hidden rounded-2xl border border-border-strong shadow-2xl"
      style="background-color: var(--bg-solid);"
      role="dialog"
      aria-modal="true"
      aria-label="自定义首页组件"
    >
      <!-- Header -->
      <div class="flex items-center justify-between gap-3 border-b border-border px-5 py-3.5">
        <div class="flex items-center gap-2.5 min-w-0">
          <span class="flex h-8 w-8 shrink-0 items-center justify-center rounded-[10px] bg-accent-soft text-accent">
            <LayoutGrid size={16} />
          </span>
          <div class="min-w-0">
            <h3 class="text-[14.5px] font-semibold text-ink">自定义首页组件</h3>
            <p class="truncate text-[11.5px] text-ink-subtle">
              把绿色工具、实时状态或常用功能固定到「总览与场景」，点击卡片直达
            </p>
          </div>
        </div>
        <button
          type="button"
          onclick={onClose}
          class="rounded-md p-1.5 text-ink-subtle hover:bg-panel-alt hover:text-ink cursor-pointer"
          aria-label="关闭"
        >
          <X size={16} />
        </button>
      </div>

      <!-- Segmented Tabs -->
      <div class="border-b border-border px-5 py-2.5 flex flex-wrap items-center justify-between gap-2 bg-panel-alt/40">
        <div class="wd-seg inline-flex flex-wrap items-center rounded-[10px] p-0.5 text-[12px]" role="tablist">
          {#each tabs as item (item.id)}
            <button
              type="button"
              role="tab"
              aria-selected={tab === item.id}
              onclick={() => {
                tab = item.id;
                query = '';
              }}
              class="rounded-[8px] px-3 py-1 font-medium cursor-pointer {tab === item.id
                ? 'wd-seg-active text-ink'
                : 'text-ink-subtle hover:text-ink'}"
            >
              {item.label}
              {#if item.id === 'external' && extTools.length > 0}
                <span class="ml-1 font-mono text-[10px] opacity-70">{extTools.length}</span>
              {/if}
            </button>
          {/each}
        </div>

        {#if tab === 'shortcuts' || tab === 'native' || (tab === 'external' && extTools.length >= 4)}
          <div class="relative w-44">
            <Search size={12.5} class="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-ink-subtle" />
            <input
              type="search"
              bind:value={query}
              placeholder="搜索…"
              class="w-full rounded-full border border-border bg-panel pl-7 pr-2.5 py-1 text-[11.5px] text-ink outline-none focus:border-accent"
            />
          </div>
        {/if}
      </div>

      <!-- Body -->
      <div class="flex-1 overflow-y-auto px-5 py-4 space-y-4">
        <!-- TAB 1: External Portable / Green Tools -->
        {#if tab === 'external'}
          <!-- Group Launcher Card Option -->
          {@const allGroupPinned = !!findWidget('ext_tools_group', '')}
          <div class="rounded-xl border border-border bg-panel-alt/65 p-3.5 space-y-2.5">
            <div class="flex flex-wrap items-center justify-between gap-2.5">
              <div class="flex items-center gap-2.5 min-w-0">
                <span class="flex h-8 w-8 shrink-0 items-center justify-center rounded-[10px] bg-accent-soft text-accent">
                  <Box size={15.5} />
                </span>
                <div class="min-w-0">
                  <div class="text-[13px] font-semibold text-ink">绿色工具合集卡片</div>
                  <div class="text-[11px] text-ink-subtle">
                    用一张中/宽卡收纳全部已收录工具，新增工具时自动同步出现
                  </div>
                </div>
              </div>
              <button
                type="button"
                onclick={() =>
                  void toggleSingletonWidget({
                    kind: 'ext_tools_group',
                    target: '',
                    size: 'md',
                    accent: 'teal',
                    label: '我的绿色工具合集',
                  })}
                class="shrink-0 inline-flex items-center gap-1 rounded-full px-3 py-1 text-[11.5px] font-medium cursor-pointer {allGroupPinned
                  ? 'border border-ok/40 bg-ok/12 text-ok'
                  : 'border border-accent/45 bg-accent-soft text-accent hover:bg-accent hover:text-white'}"
              >
                {#if allGroupPinned}
                  <Check size={12} />
                  <span>已在首页</span>
                {:else}
                  <Plus size={12} />
                  <span>添加合集卡</span>
                {/if}
              </button>
            </div>

            {#if extCategories.length > 1}
              <div class="flex flex-wrap items-center gap-1.5 border-t border-border/60 pt-2 text-[11px]">
                <span class="text-ink-subtle">按分类添加合集：</span>
                {#each extCategories as cat}
                  {@const pinned = !!findWidget('ext_tools_group', cat)}
                  <button
                    type="button"
                    onclick={() =>
                      void toggleSingletonWidget({
                        kind: 'ext_tools_group',
                        target: cat,
                        size: 'md',
                        label: `绿色工具 · ${cat}`,
                      })}
                    class="inline-flex items-center gap-1 rounded-full border px-2 py-0.5 cursor-pointer {pinned
                      ? 'border-ok/40 bg-ok/12 text-ok'
                      : 'border-border bg-panel text-ink-muted hover:border-accent/45 hover:text-accent'}"
                  >
                    {#if pinned}<Check size={10} />{:else}<Plus size={10} />{/if}
                    <span>{cat}</span>
                  </button>
                {/each}
              </div>
            {/if}
          </div>

          <!-- Individual Tools Section Header -->
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div class="text-[12px] font-semibold text-ink-muted">
              独立启动卡片（每个工具一张专属卡片）
            </div>
            <div class="flex items-center gap-2 text-[11.5px]">
              {#if extTools.length > 1}
                <button
                  type="button"
                  onclick={() => void pinAllExtToolsIndividually()}
                  class="text-ink-muted hover:text-accent cursor-pointer"
                >
                  全部上首页
                </button>
                <span class="text-border-strong">|</span>
              {/if}
              <button
                type="button"
                onclick={() => (showQuickAddTool = !showQuickAddTool)}
                class="inline-flex items-center gap-1 font-medium text-accent hover:underline cursor-pointer"
              >
                <Plus size={12.5} />
                <span>{showQuickAddTool ? '收起表单' : '收录新工具并上首页'}</span>
              </button>
            </div>
          </div>

          <!-- Quick Add New Green Tool Form -->
          {#if showQuickAddTool}
            <div class="rounded-xl border border-accent/40 bg-accent-soft/20 p-3.5 space-y-2.5 text-[12px]">
              <div class="flex gap-2">
                <input
                  type="text"
                  bind:value={newToolPath}
                  placeholder="选择或粘贴程序路径（.exe / .bat / .cmd / .msc）"
                  class="min-w-0 flex-1 rounded-lg border border-border bg-panel px-2.5 py-1.5 font-mono text-[11.5px] text-ink outline-none focus:border-accent"
                />
                <button
                  type="button"
                  onclick={() => void pickNewToolExe()}
                  disabled={!appStore.inTauri}
                  class="shrink-0 inline-flex items-center gap-1 rounded-lg border border-border bg-panel px-3 py-1.5 text-[11.5px] text-ink hover:border-accent disabled:opacity-45 cursor-pointer"
                >
                  <FolderOpen size={13} />
                  <span>浏览</span>
                </button>
              </div>
              <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
                <input
                  type="text"
                  bind:value={newToolName}
                  placeholder="显示名称（选文件后自动识别）"
                  class="rounded-lg border border-border bg-panel px-2.5 py-1.5 text-ink outline-none focus:border-accent"
                />
                <input
                  type="text"
                  bind:value={newToolCat}
                  placeholder="分类（如 常用工具 / 硬件检测）"
                  class="rounded-lg border border-border bg-panel px-2.5 py-1.5 text-ink outline-none focus:border-accent"
                />
              </div>
              <input
                type="text"
                bind:value={newToolDesc}
                placeholder="一句话说明（可选）"
                class="w-full rounded-lg border border-border bg-panel px-2.5 py-1.5 text-ink outline-none focus:border-accent"
              />
              <div class="flex flex-wrap items-center justify-between gap-2 pt-0.5">
                <label class="inline-flex items-center gap-1.5 text-[11.5px] text-ink-muted cursor-pointer">
                  <input type="checkbox" bind:checked={newToolAdmin} class="h-3.5 w-3.5 accent-accent" />
                  <span>默认以管理员身份启动</span>
                </label>
                <div class="flex items-center gap-2">
                  <button
                    type="button"
                    onclick={() => (showQuickAddTool = false)}
                    class="rounded-full border border-border bg-panel px-3 py-1 text-[11.5px] text-ink-muted hover:text-ink cursor-pointer"
                  >
                    取消
                  </button>
                  <button
                    type="button"
                    onclick={() => void saveAndPinNewTool()}
                    disabled={!appStore.inTauri || !newToolName.trim() || !newToolPath.trim() || savingTool}
                    class="wd-btn-glass-pri rounded-full px-3.5 py-1 text-[11.5px] font-medium disabled:opacity-45 cursor-pointer"
                  >
                    {savingTool ? '保存中…' : '保存并固定到首页'}
                  </button>
                </div>
              </div>
            </div>
          {/if}

          {#if filteredExtTools.length === 0}
            <div class="rounded-xl border border-dashed border-border py-9 text-center space-y-2">
              <div class="text-[12.5px] text-ink-muted">
                {extTools.length === 0 ? '还没有收录任何外部绿色工具' : '没有匹配的绿色工具'}
              </div>
              {#if extTools.length === 0}
                <div class="text-[11.5px] text-ink-subtle">
                  点上方「收录新工具并上首页」即可选择本机便携 exe，零体积膨胀。
                </div>
              {/if}
            </div>
          {:else}
            <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
              {#each filteredExtTools as t (t.id)}
                {@const pinned = appStore.isExternalToolPinned(t.id)}
                {@const pal = toolPal(t)}
                <button
                  type="button"
                  onclick={() => void appStore.togglePinExternalTool(t)}
                  class="flex items-center justify-between gap-2.5 rounded-xl border p-2.5 text-left transition-colors cursor-pointer {pinned
                    ? 'border-ok/45 bg-ok/8'
                    : 'border-border bg-panel-alt/55 hover:border-border-strong hover:bg-panel'}"
                >
                  <div class="flex min-w-0 items-center gap-2.5">
                    <span
                      class="wd-mac-badge flex h-9 w-9 shrink-0 items-center justify-center rounded-[10px] font-mono text-[12px] font-bold"
                      style="background:{t.exists ? pal.grad : 'var(--bg-track)'};color:{t.exists ? pal.ink : 'var(--text-subtle)'};"
                    >
                      {toolGlyph(t.name)}
                    </span>
                    <div class="min-w-0">
                      <div class="flex items-center gap-1.5">
                        <span class="truncate text-[12.5px] font-semibold text-ink">{t.name}</span>
                        {#if !t.exists}
                          <span class="shrink-0 rounded bg-danger/15 px-1 text-[9.5px] text-danger">失效</span>
                        {/if}
                      </div>
                      <div class="truncate text-[11px] text-ink-subtle">
                        {t.category} · {exeFileName(t.exePath)}
                      </div>
                    </div>
                  </div>
                  <span
                    class="shrink-0 inline-flex items-center gap-1 rounded-full px-2.5 py-1 text-[11px] font-medium {pinned
                      ? 'bg-ok/15 text-ok'
                      : 'bg-panel text-ink-muted border border-border'}"
                  >
                    {#if pinned}
                      <Check size={11} />
                      <span>已固定</span>
                    {:else}
                      <Plus size={11} />
                      <span>添加</span>
                    {/if}
                  </span>
                </button>
              {/each}
            </div>
          {/if}

        <!-- TAB 2: Live System & Utility Widgets -->
        {:else if tab === 'live'}
          <div class="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
            {#each LIVE_WIDGET_CATALOG as item (item.kind)}
              {@const existing = findWidget(item.kind, '')}
              {@const pal = resolveAccentPalette(item.defaultAccent, item.kind, {
                isWarm,
                isDark,
              })}
              <div
                class="flex flex-col justify-between gap-3 rounded-xl border p-3.5 transition-colors {existing && !item.allowMultiple
                  ? 'border-ok/45 bg-ok/7'
                  : 'border-border bg-panel-alt/55 hover:border-border-strong'}"
              >
                <div class="flex items-start gap-2.5">
                  <span
                    class="wd-mac-badge flex h-8 w-8 shrink-0 items-center justify-center rounded-[10px]"
                    style="background:{pal.grad};color:{pal.ink};"
                  >
                    {#if item.kind === 'peripheral_battery'}
                      <BatteryFull size={15} />
                    {:else if item.kind === 'proxy_traffic'}
                      <BarChart3 size={15} />
                    {:else if item.kind === 'cursor_guard'}
                      <Crosshair size={15} />
                    {:else if item.kind === 'all_disks'}
                      <HardDrive size={15} />
                    {:else if item.kind === 'quick_tools'}
                      <Pipette size={15} />
                    {:else if item.kind === 'power_actions'}
                      <Power size={15} />
                    {:else if item.kind === 'system_brief'}
                      <Cpu size={15} />
                    {:else if item.kind === 'favorites_grid'}
                      <Star size={15} />
                    {:else if item.kind === 'weather'}
                      <CloudSun size={15} />
                    {:else if item.kind === 'mijia'}
                      <HousePlug size={15} />
                    {:else if item.kind === 'calendar'}
                      <CalendarDays size={15} />
                    {:else}
                      <StickyNote size={15} />
                    {/if}
                  </span>
                  <div class="min-w-0 flex-1">
                    <div class="flex flex-wrap items-center gap-1.5">
                      <span class="text-[13px] font-semibold text-ink">{item.label}</span>
                      <span class="rounded bg-panel px-1.5 py-[1px] text-[9.5px] text-ink-subtle border border-border">
                        {item.badge}
                      </span>
                    </div>
                    <p class="mt-1 text-[11.5px] leading-relaxed text-ink-muted">{item.desc}</p>
                  </div>
                </div>

                <div class="flex items-center justify-between border-t border-border/60 pt-2 text-[11px]">
                  {#if item.kind === 'weather' && !existing}
                    <WeatherAdd />
                  {:else}
                    <span class="text-ink-subtle">默认 {sizeLabel(item.defaultSize)}（可随时调整）</span>
                  {/if}
                  {#if item.allowMultiple}
                    <button
                      type="button"
                      onclick={() =>
                        void appStore.addDashboardWidget({
                          kind: item.kind,
                          size: item.defaultSize,
                          accent: item.defaultAccent,
                          toastLabel: item.label,
                        })}
                      class="inline-flex items-center gap-1 rounded-full border border-accent/45 bg-accent-soft px-2.5 py-0.5 font-medium text-accent hover:bg-accent hover:text-white cursor-pointer"
                    >
                      <Plus size={11} />
                      <span>{existing ? '再加一张' : '添加'}</span>
                    </button>
                  {:else if item.kind !== 'weather' || existing}
                    <button
                      type="button"
                      onclick={() =>
                        void toggleSingletonWidget({
                          kind: item.kind,
                          size: item.defaultSize,
                          accent: item.defaultAccent,
                          label: item.label,
                        })}
                      class="inline-flex items-center gap-1 rounded-full px-2.5 py-0.5 font-medium cursor-pointer {existing
                        ? 'bg-ok/15 text-ok'
                        : 'border border-accent/45 bg-accent-soft text-accent hover:bg-accent hover:text-white'}"
                    >
                      {#if existing}
                        <Check size={11} />
                        <span>已添加</span>
                      {:else}
                        <Plus size={11} />
                        <span>添加</span>
                      {/if}
                    </button>
                  {/if}
                </div>
              </div>
            {/each}
          </div>

        <!-- TAB 3: WinDeck Built-in Modules & Sub-Tools -->
        {:else if tab === 'shortcuts'}
          <div class="space-y-4">
            {#if filteredSubTools.length > 0}
              <div class="space-y-2">
                <div class="text-[11.5px] font-semibold text-ink-muted">
                  高频子功能直达（{filteredSubTools.length}）
                </div>
                <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
                  {#each filteredSubTools as s (s.id)}
                    {@const targetKey = `${s.route}:${s.tab}`}
                    {@const pinned = !!findWidget('sub_tool', targetKey) || !!findWidget('sub_tool', s.id)}
                    <button
                      type="button"
                      onclick={() =>
                        void toggleSingletonWidget({
                          kind: 'sub_tool',
                          target: targetKey,
                          size: 'sm',
                          label: s.label,
                        })}
                      class="flex items-center justify-between gap-2 rounded-xl border p-2.5 text-left transition-colors cursor-pointer {pinned
                        ? 'border-ok/45 bg-ok/8'
                        : 'border-border bg-panel-alt/55 hover:border-border-strong hover:bg-panel'}"
                    >
                      <div class="flex min-w-0 items-center gap-2.5">
                        <span class="flex h-7 w-7 shrink-0 items-center justify-center rounded-[8px] bg-accent-soft text-accent">
                          <ModuleIcon route={s.route} size={13.5} />
                        </span>
                        <div class="min-w-0">
                          <div class="truncate text-[12px] font-medium text-ink">{s.label}</div>
                          <div class="truncate text-[10.5px] text-ink-subtle">{s.desc}</div>
                        </div>
                      </div>
                      <span
                        class="shrink-0 inline-flex h-6 w-6 items-center justify-center rounded-full {pinned
                          ? 'bg-ok/15 text-ok'
                          : 'border border-border bg-panel text-ink-subtle'}"
                      >
                        {#if pinned}<Check size={12} />{:else}<Plus size={12} />{/if}
                      </span>
                    </button>
                  {/each}
                </div>
              </div>
            {/if}

            {#if filteredModules.length > 0}
              <div class="space-y-2">
                <div class="text-[11.5px] font-semibold text-ink-muted">
                  功能模块入口（{filteredModules.length}）
                </div>
                <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
                  {#each filteredModules as m (m.id)}
                    {@const pinned = !!findWidget('sub_tool', m.id)}
                    <button
                      type="button"
                      onclick={() =>
                        void toggleSingletonWidget({
                          kind: 'sub_tool',
                          target: m.id,
                          size: 'sm',
                          label: m.label,
                        })}
                      class="flex items-center justify-between gap-2 rounded-xl border p-2.5 text-left transition-colors cursor-pointer {pinned
                        ? 'border-ok/45 bg-ok/8'
                        : 'border-border bg-panel-alt/55 hover:border-border-strong hover:bg-panel'}"
                    >
                      <div class="flex min-w-0 items-center gap-2.5">
                        {#if m.id !== 'streaming'}
                          <span class="flex h-7 w-7 shrink-0 items-center justify-center rounded-[8px] bg-panel text-ink-muted border border-border">
                            <ModuleIcon route={m.id} size={13.5} />
                          </span>
                        {/if}
                        <div class="min-w-0">
                          <div class="truncate text-[12px] font-medium text-ink">{m.label}</div>
                          <div class="truncate text-[10.5px] text-ink-subtle">{m.shortDesc}</div>
                        </div>
                      </div>
                      <span
                        class="shrink-0 inline-flex h-6 w-6 items-center justify-center rounded-full {pinned
                          ? 'bg-ok/15 text-ok'
                          : 'border border-border bg-panel text-ink-subtle'}"
                      >
                        {#if pinned}<Check size={12} />{:else}<Plus size={12} />{/if}
                      </span>
                    </button>
                  {/each}
                </div>
              </div>
            {/if}

            {#if filteredSubTools.length === 0 && filteredModules.length === 0}
              <div class="py-10 text-center text-[12px] text-ink-subtle">没有匹配的功能入口</div>
            {/if}
          </div>

        <!-- TAB 4: Windows Native Whitelisted Tools -->
        {:else if tab === 'native'}
          {#if filteredNativeTools.length === 0}
            <div class="py-10 text-center text-[12px] text-ink-subtle">没有匹配的系统工具</div>
          {:else}
            <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
              {#each filteredNativeTools as nt (nt.id)}
                {@const pinned = !!findWidget('native_tool', nt.id)}
                <button
                  type="button"
                  onclick={() =>
                    void toggleSingletonWidget({
                      kind: 'native_tool',
                      target: nt.id,
                      size: 'sm',
                      label: nt.label,
                    })}
                  class="flex items-center justify-between gap-2 rounded-xl border p-2.5 text-left transition-colors cursor-pointer {pinned
                    ? 'border-ok/45 bg-ok/8'
                    : 'border-border bg-panel-alt/55 hover:border-border-strong hover:bg-panel'}"
                >
                  <div class="flex min-w-0 items-center gap-2.5">
                    <span class="flex h-7 w-7 shrink-0 items-center justify-center rounded-[8px] bg-panel text-ink-muted border border-border">
                      <Terminal size={13} />
                    </span>
                    <div class="min-w-0">
                      <div class="flex items-center gap-1.5">
                        <span class="truncate text-[12px] font-medium text-ink">{nt.label}</span>
                        <span class="truncate font-mono text-[10px] text-ink-subtle">{nt.cmd}</span>
                      </div>
                      <div class="truncate text-[10.5px] text-ink-subtle">{nt.desc}</div>
                    </div>
                  </div>
                  <span
                    class="shrink-0 inline-flex h-6 w-6 items-center justify-center rounded-full {pinned
                      ? 'bg-ok/15 text-ok'
                      : 'border border-border bg-panel text-ink-subtle'}"
                  >
                    {#if pinned}<Check size={12} />{:else}<Plus size={12} />{/if}
                  </span>
                </button>
              {/each}
            </div>
          {/if}

        <!-- TAB 5: Homepage Section Order & Visibility -->
        {:else}
          <div class="space-y-3">
            <p class="text-[12px] text-ink-subtle">
              自由调整「总览与场景」各区块的上下顺序（例如把「我的自定义组件」置顶到第一行），或隐藏暂时不看的区块。
            </p>
            <div class="space-y-1.5">
              {#each layout.sectionOrder as secId, idx (secId)}
                {@const meta = sectionMeta(secId)}
                {@const hidden = layout.hiddenSections.includes(secId)}
                <div
                  class="flex items-center justify-between gap-3 rounded-xl border px-3.5 py-2.5 {hidden
                    ? 'border-border/60 bg-panel-alt/30 opacity-65'
                    : secId === 'widgets'
                      ? 'border-accent/40 bg-accent-soft/15'
                      : 'border-border bg-panel-alt/60'}"
                >
                  <div class="flex min-w-0 items-center gap-2.5">
                    <span class="font-mono text-[11px] text-ink-subtle w-4 text-center">{idx + 1}</span>
                    <Layers size={14} class={secId === 'widgets' ? 'text-accent shrink-0' : 'text-ink-subtle shrink-0'} />
                    <div class="min-w-0">
                      <div class="flex items-center gap-1.5">
                        <span class="truncate text-[12.5px] font-semibold text-ink">{meta.label}</span>
                        {#if secId === 'widgets'}
                          <span class="rounded bg-accent-soft px-1.5 py-[0.5px] font-mono text-[9.5px] text-accent">
                            {widgets.length} 项
                          </span>
                        {/if}
                      </div>
                      <div class="truncate text-[11px] text-ink-subtle">{meta.desc}</div>
                    </div>
                  </div>
                  <div class="flex shrink-0 items-center gap-1">
                    <button
                      type="button"
                      onclick={() => void appStore.moveDashboardSection(secId, -1)}
                      disabled={idx === 0}
                      title="上移"
                      class="rounded-md border border-border bg-panel p-1 text-ink-muted hover:text-ink disabled:opacity-30 cursor-pointer"
                    >
                      <ArrowUp size={12.5} />
                    </button>
                    <button
                      type="button"
                      onclick={() => void appStore.moveDashboardSection(secId, 1)}
                      disabled={idx === layout.sectionOrder.length - 1}
                      title="下移"
                      class="rounded-md border border-border bg-panel p-1 text-ink-muted hover:text-ink disabled:opacity-30 cursor-pointer"
                    >
                      <ArrowDown size={12.5} />
                    </button>
                    <button
                      type="button"
                      onclick={() => void appStore.toggleDashboardSection(secId)}
                      title={hidden ? '显示此区块' : '隐藏此区块'}
                      class="ml-1 inline-flex items-center gap-1 rounded-md border px-2 py-1 text-[11px] cursor-pointer {hidden
                        ? 'border-border bg-panel text-ink-subtle hover:text-ink'
                        : 'border-border bg-panel text-ink hover:border-border-strong'}"
                    >
                      {#if hidden}
                        <EyeOff size={12} />
                        <span>已隐藏</span>
                      {:else}
                        <Eye size={12} />
                        <span>显示</span>
                      {/if}
                    </button>
                  </div>
                </div>
              {/each}
            </div>

            <div class="flex flex-wrap items-center justify-between gap-2 border-t border-border pt-3">
              <button
                type="button"
                onclick={() => void appStore.resetDashboardLayout(false)}
                class="inline-flex items-center gap-1.5 rounded-full border border-border bg-panel-alt px-3 py-1 text-[11.5px] text-ink-muted hover:text-ink cursor-pointer"
              >
                <RotateCcw size={12} />
                <span>恢复默认顺序与显隐</span>
              </button>

              {#if widgets.length > 0}
                <button
                  type="button"
                  onclick={() => {
                    if (!confirmClearAll) {
                      confirmClearAll = true;
                      return;
                    }
                    confirmClearAll = false;
                    void appStore.resetDashboardLayout(true);
                  }}
                  class="inline-flex items-center gap-1 rounded-full border px-3 py-1 text-[11.5px] cursor-pointer {confirmClearAll
                    ? 'border-danger bg-danger text-white'
                    : 'border-danger/35 bg-danger/8 text-danger hover:bg-danger/15'}"
                >
                  <Trash2 size={12} />
                  <span>{confirmClearAll ? '再次点击确认清空' : '清空全部自定义组件'}</span>
                </button>
              {/if}
            </div>
          </div>
        {/if}
      </div>

      <!-- Footer -->
      <div class="flex flex-wrap items-center justify-between gap-2 border-t border-border bg-panel-alt/70 px-5 py-3">
        <span class="text-[11.5px] text-ink-subtle">
          已固定 <strong class="font-mono text-ink">{widgets.length}</strong> / 48 个组件（随配置备份自动同步）
        </span>
        <div class="flex items-center gap-2">
          {#if widgets.length > 0}
            <button
              type="button"
              onclick={() => {
                onClose();
                onEnterEditMode();
              }}
              class="rounded-full border border-border-strong bg-panel px-3.5 py-1.5 text-[12px] font-medium text-ink hover:border-accent/50 hover:text-accent cursor-pointer"
            >
              拖拽调序 / 改尺寸
            </button>
          {/if}
          <button
            type="button"
            onclick={onClose}
            class="wd-btn-glass-pri rounded-full px-4 py-1.5 text-[12px] font-medium hover:opacity-92 cursor-pointer"
          >
            完成
          </button>
        </div>
      </div>
    </div>
  </div>
{/if}
