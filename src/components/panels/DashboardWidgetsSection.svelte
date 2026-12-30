<script lang="ts">
  import { onDestroy } from 'svelte';
  import {
    ArrowLeft,
    ArrowRight,
    ArrowUpRight,
    BarChart3,
    BatteryCharging,
    BatteryFull,
    BatteryLow,
    BatteryMedium,
    Box,
    Check,
    Clipboard,
    Cpu,
    Crosshair,
    Eraser,
    FolderOpen,
    Gamepad2,
    GripVertical,
    HardDrive,
    Headphones,
    History,
    Keyboard,
    LayoutGrid,
    Lock,
    MonitorOff,
    Moon,
    Mouse,
    Palette,
    Pencil,
    Pipette,
    Plus,
    Power,
    RefreshCw,
    RotateCcw,
    Shield,
    Smartphone,
    Star,
    StickyNote,
    Terminal,
    Trash2,
    Type,
    Unlock,
    X,
  } from 'lucide-svelte';
  import ModuleIcon from '../ModuleIcon.svelte';
  import CalendarWidget from './CalendarWidget.svelte';
  import WeatherWidget from './WeatherWidget.svelte';
  import { api, formatApiError } from '../../lib/api';
  import { MODULES, SUB_TOOL_SHORTCUTS } from '../../lib/catalog';
  import { formatBytes, formatUptime } from '../../lib/format';
  import { appStore } from '../../lib/stores/app.svelte';
  import { taskStore } from '../../lib/stores/tasks.svelte';
  import {
    exeFileName,
    NATIVE_TOOL_CATALOG,
    normalizeDriveLabel,
    resolveAccentPalette,
    toolGlyph,
    WIDGET_ACCENT_OPTIONS,
    widgetSizeColClass,
  } from '../../lib/widgets';
  import type {
    BluetoothDeviceInfo,
    CursorGuardConfig,
    CursorGuardStatus,
    DashboardExtra,
    DashboardWidgetAccent,
    DashboardWidgetItem,
    DashboardWidgetSize,
    ExternalToolEntry,
    InstantPowerAction,
    ProxyTrafficStatus,
    RouteId,
  } from '../../lib/types';

  export type WidgetGalleryTab = 'external' | 'live' | 'shortcuts' | 'native' | 'layout';

  interface Props {
    extra: DashboardExtra | null;
    editing: boolean;
    onToggleEdit: () => void;
    onOpenGallery: (tab?: WidgetGalleryTab, openAddTool?: boolean) => void;
  }

  let { extra, editing, onToggleEdit, onOpenGallery }: Props = $props();

  let isDark = $derived(appStore.resolvedTheme === 'dark');
  let isWarm = $derived(isDark && appStore.settings.glassTint === 'warm');
  let isSimple = $derived(appStore.settings.uiMode === 'simple');
  let ov = $derived(appStore.overview);
  let widgets = $derived(appStore.dashboardLayout.widgets);
  let extTools = $derived(appStore.externalTools);

  let hasBatteryWidget = $derived(widgets.some((w) => w.kind === 'peripheral_battery'));
  let hasProxyTrafficWidget = $derived(widgets.some((w) => w.kind === 'proxy_traffic'));
  let hasCursorWidget = $derived(widgets.some((w) => w.kind === 'cursor_guard'));

  // Lazy peripheral battery state (only polled when widget is actually pinned)
  let btDevices = $state<BluetoothDeviceInfo[]>([]);
  let btLoading = $state(false);
  let btLoadedOnce = $state(false);
  let btHotplugActive = $state(false);

  // Lazy proxy traffic widget state (only queried when pinned)
  let proxyTrafficStatus = $state<ProxyTrafficStatus | null>(null);
  let proxyTrafficBusy = $state(false);
  let proxyTrafficLoadedOnce = $state(false);

  // Lazy cursor guard state (only queried when widget is actually pinned)
  let cursorStatus = $state<CursorGuardStatus | null>(null);
  let cursorBusy = $state(false);
  let cursorLoadedOnce = $state(false);

  // Drag-and-drop reorder state (edit mode)
  let dragIndex = $state<number | null>(null);
  let dropIndex = $state<number | null>(null);

  // Per-card customize drawer (title & accent color in edit mode)
  let customizeId = $state<string | null>(null);
  let customTitleDraft = $state('');

  // Inline note editing state
  let editingNoteId = $state<string | null>(null);
  let noteDraft = $state('');

  // Power action double-click confirmation
  let confirmPowerKey = $state<string | null>(null);
  let confirmPowerTimer: ReturnType<typeof setTimeout> | null = null;
  let quickBusy = $state<string | null>(null);

  $effect(() => {
    if (!editing) {
      customizeId = null;
      dragIndex = null;
      dropIndex = null;
    }
  });

  // Sync battery widget lazily + ref-counted hotplug hook
  $effect(() => {
    if (!hasBatteryWidget) {
      btLoadedOnce = false;
      return;
    }
    appStore.acquireBtHotplug();
    if (appStore.inTauri && !btLoadedOnce && !btLoading) {
      void loadBtStatus(false);
    }
    return () => {
      appStore.releaseBtHotplug();
    };
  });

  $effect(() => {
    const tk = appStore.btTick;
    if (hasBatteryWidget && tk?.devices) {
      btDevices = tk.devices;
      btLoadedOnce = true;
    }
  });

  // Sync proxy traffic widget lazily
  $effect(() => {
    if (!hasProxyTrafficWidget) {
      proxyTrafficLoadedOnce = false;
      return;
    }
    if (appStore.inTauri && !proxyTrafficLoadedOnce) {
      void loadProxyTrafficStatus();
    }
  });

  $effect(() => {
    const tk = appStore.proxyTrafficTick;
    if (hasProxyTrafficWidget && tk && proxyTrafficStatus) {
      proxyTrafficStatus = {
        ...proxyTrafficStatus,
        running: tk.running,
        captureMode: tk.captureMode,
        liveProxyRxBps: tk.liveProxyRxBps,
        liveProxyTxBps: tk.liveProxyTxBps,
        today: tk.today,
        month: tk.month,
        topLiveApps: tk.topLiveApps,
        quotaAlert: tk.quotaAlert,
      };
    }
  });

  // Sync cursor guard widget lazily
  $effect(() => {
    if (!hasCursorWidget) {
      cursorLoadedOnce = false;
      return;
    }
    if (appStore.inTauri && !cursorLoadedOnce) {
      void loadCursorStatus();
    }
  });

  $effect(() => {
    const tk = appStore.cursorTick;
    if (hasCursorWidget && tk && cursorStatus) {
      cursorStatus = {
        ...cursorStatus,
        running: tk.running,
        hotkeyActive: tk.hotkeyActive,
        hotkeyError: tk.hotkeyError,
        totalDetections: tk.totalDetections,
        totalUnlocks: tk.totalUnlocks,
        snapshot: tk.snapshot,
      };
    }
  });

  onDestroy(() => {
    if (confirmPowerTimer) clearTimeout(confirmPowerTimer);
  });

  async function loadBtStatus(manual: boolean) {
    if (!appStore.inTauri || btLoading) return;
    btLoading = true;
    try {
      const res = manual
        ? await api.refreshBluetoothDevices(false)
        : await api.getBluetoothStatus();
      btDevices = res.devices;
      btHotplugActive = Boolean(res.hotplugActive);
      btLoadedOnce = true;
      if (manual) appStore.pushToast('info', '已刷新无线外设电量');
    } catch (err) {
      if (manual) appStore.pushToast('warn', formatApiError(err));
    } finally {
      btLoading = false;
    }
  }

  async function loadProxyTrafficStatus() {
    if (!appStore.inTauri) return;
    try {
      proxyTrafficStatus = await api.getProxyTrafficStatus();
      proxyTrafficLoadedOnce = true;
    } catch {
      // ignore transient error
    }
  }

  async function toggleProxyTrafficWidget() {
    if (!appStore.inTauri || proxyTrafficBusy) return;
    proxyTrafficBusy = true;
    try {
      const cur = proxyTrafficStatus ?? (await api.getProxyTrafficStatus());
      const res = await api.saveProxyTrafficConfig({
        ...cur.config,
        enabled: !cur.config.enabled,
      });
      proxyTrafficStatus = res;
      appStore.pushToast(
        'info',
        res.config.enabled ? '梯子流量后台监控已开启' : '梯子流量监控已暂停',
      );
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      proxyTrafficBusy = false;
    }
  }

  async function loadCursorStatus() {
    if (!appStore.inTauri) return;
    try {
      cursorStatus = await api.getCursorGuardStatus();
      cursorLoadedOnce = true;
    } catch {
      // ignore transient error
    }
  }

  async function toggleCursorGuard() {
    if (!appStore.inTauri || cursorBusy) return;
    cursorBusy = true;
    try {
      const cur = cursorStatus ?? (await api.getCursorGuardStatus());
      const nextCfg: CursorGuardConfig = { ...cur.config, enabled: !cur.config.enabled };
      const res = await api.saveCursorGuardConfig(nextCfg);
      cursorStatus = res;
      appStore.pushToast(
        'info',
        res.config.enabled ? '鼠标锁定监控已开启' : '鼠标锁定监控已暂停',
      );
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      cursorBusy = false;
    }
  }

  async function runClipboardQuick(mode: 'plain' | 'clear') {
    if (!appStore.inTauri || quickBusy) return;
    quickBusy = `clip:${mode}`;
    try {
      const res = await api.clipboardQuickAction(mode);
      appStore.pushToast(res.ok ? 'ok' : 'info', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      quickBusy = null;
    }
  }

  async function triggerPowerAction(action: InstantPowerAction, label: string, needsConfirm: boolean) {
    if (!appStore.inTauri || appStore.busyLabel) return;
    if (needsConfirm && confirmPowerKey !== action) {
      confirmPowerKey = action;
      if (confirmPowerTimer) clearTimeout(confirmPowerTimer);
      confirmPowerTimer = setTimeout(() => {
        confirmPowerKey = null;
      }, 4000);
      return;
    }
    confirmPowerKey = null;
    if (confirmPowerTimer) {
      clearTimeout(confirmPowerTimer);
      confirmPowerTimer = null;
    }
    appStore.busyLabel = `正在执行「${label}」…`;
    try {
      const res = await api.executeAction('schedule.power_now', {
        action,
        delaySecs: 0,
        force: false,
      });
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  function findExtTool(id: string): ExternalToolEntry | undefined {
    return extTools.find((t) => t.id === id);
  }

  function filterGroupTools(category: string): ExternalToolEntry[] {
    const cat = category.trim();
    if (!cat) return extTools;
    return extTools.filter((t) => t.category === cat);
  }

  function resolveSubTool(target: string): {
    route: RouteId;
    tab: string | null;
    label: string;
    desc: string;
    groupLabel: string;
  } | null {
    const sub = SUB_TOOL_SHORTCUTS.find(
      (s) => s.id === target || `${s.route}:${s.tab}` === target,
    );
    if (sub) {
      const mod = MODULES.find((m) => m.id === sub.route);
      return {
        route: sub.route,
        tab: sub.tab,
        label: sub.label,
        desc: sub.desc,
        groupLabel: mod?.label ?? '子功能',
      };
    }
    const [rPart, tPart] = target.split(':');
    const mod = MODULES.find((m) => m.id === rPart);
    if (mod) {
      return {
        route: mod.id,
        tab: tPart || null,
        label: mod.label,
        desc: mod.shortDesc,
        groupLabel: '功能模块',
      };
    }
    return null;
  }

  function resolveNativeTool(target: string) {
    return NATIVE_TOOL_CATALOG.find((n) => n.id === target) ?? null;
  }

  function paletteFor(w: DashboardWidgetItem, fallbackSeed: string) {
    return resolveAccentPalette(w.accent, fallbackSeed, { isWarm, isDark });
  }

  function defaultTitleFor(w: DashboardWidgetItem): string {
    switch (w.kind) {
      case 'ext_tool':
        return findExtTool(w.target)?.name ?? '已移除工具';
      case 'ext_tools_group':
        return w.target.trim() ? `绿色工具 · ${w.target.trim()}` : '我的绿色工具';
      case 'sub_tool':
        return resolveSubTool(w.target)?.label ?? '功能直达';
      case 'native_tool':
        return resolveNativeTool(w.target)?.label ?? '系统工具';
      case 'peripheral_battery':
        return '无线外设电量';
      case 'proxy_traffic':
        return '梯子流量统计';
      case 'cursor_guard':
        return '鼠标锁定守护';
      case 'quick_tools':
        return '快捷小工具';
      case 'all_disks':
        return '全部磁盘空间';
      case 'power_actions':
        return '快捷电源操作';
      case 'system_brief':
        return '硬件与系统摘要';
      case 'favorites_grid':
        return '我的收藏夹';
      case 'calendar':
        return '日历与节日';
      case 'mijia':
        return '米家';
      case 'weather':
        return '像素天气';
      case 'note':
        return '备忘便签';
    }
  }

  function openCustomize(w: DashboardWidgetItem) {
    if (customizeId === w.id) {
      customizeId = null;
      return;
    }
    customizeId = w.id;
    customTitleDraft = w.customTitle ?? '';
  }

  function commitCustomTitle(w: DashboardWidgetItem) {
    const trimmed = customTitleDraft.trim();
    if ((w.customTitle ?? '') !== trimmed) {
      void appStore.updateDashboardWidget(w.id, { customTitle: trimmed || null });
    }
  }

  function startNoteEdit(w: DashboardWidgetItem) {
    if (editing) return;
    editingNoteId = w.id;
    noteDraft = w.noteText ?? '';
  }

  function saveNoteEdit(w: DashboardWidgetItem) {
    editingNoteId = null;
    if ((w.noteText ?? '') !== noteDraft) {
      void appStore.updateDashboardWidget(w.id, { noteText: noteDraft });
    }
  }

  function sortedBatteryDevices(limit: number): BluetoothDeviceInfo[] {
    const list = btDevices.filter((d) => !d.ignored && d.batteryPercent !== null);
    list.sort((a, b) => {
      if (a.connected !== b.connected) return a.connected ? -1 : 1;
      const aLow = a.isLow && a.chargingStatus !== 'charging' && a.chargingStatus !== 'full';
      const bLow = b.isLow && b.chargingStatus !== 'charging' && b.chargingStatus !== 'full';
      if (aLow !== bLow) return aLow ? -1 : 1;
      return (a.batteryPercent ?? 100) - (b.batteryPercent ?? 100);
    });
    return list.slice(0, limit);
  }

  function transportTag(d: BluetoothDeviceInfo): string {
    if (d.transport === '2.4g') return '2.4G';
    if (d.transport === 'xinput') return 'Xbox';
    if (d.transport === 'usb') return 'USB';
    if (d.transport === 'ble' || d.isBle) return 'BLE';
    return 'BT';
  }

  function handleDragStart(e: DragEvent, idx: number) {
    if (!editing) return;
    dragIndex = idx;
    dropIndex = idx;
    if (e.dataTransfer) {
      e.dataTransfer.effectAllowed = 'move';
      e.dataTransfer.setData('text/plain', String(idx));
    }
  }

  function handleDragOver(e: DragEvent, idx: number) {
    if (!editing || dragIndex === null) return;
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = 'move';
    dropIndex = idx;
  }

  function handleDrop(e: DragEvent, idx: number) {
    if (!editing || dragIndex === null) return;
    e.preventDefault();
    const from = dragIndex;
    dragIndex = null;
    dropIndex = null;
    if (from !== idx) {
      void appStore.moveDashboardWidget(from, idx);
    }
  }

  function handleDragEnd() {
    dragIndex = null;
    dropIndex = null;
  }

  const sizeOptions: { id: DashboardWidgetSize; label: string }[] = [
    { id: 'sm', label: '小' },
    { id: 'md', label: '中' },
    { id: 'lg', label: '宽' },
  ];

  const powerButtons: {
    action: InstantPowerAction;
    label: string;
    hint: string;
    confirm: boolean;
  }[] = [
    { action: 'lock', label: '锁定屏幕', hint: 'Win+L', confirm: false },
    { action: 'display_off', label: '仅熄屏', hint: '主机运行', confirm: false },
    { action: 'sleep', label: '睡眠 S3', hint: '快速唤醒', confirm: true },
    { action: 'hibernate', label: '休眠 S4', hint: '断电保现场', confirm: true },
    { action: 'restart_uefi', label: '进 BIOS', hint: '重启到固件', confirm: true },
  ];
</script>

{#if widgets.length > 0 || editing}
  <div data-qs-busy={confirmPowerKey ? true : undefined}>
    <div class="mb-2 flex flex-wrap items-center justify-between gap-2 px-0.5">
      <div class="flex flex-wrap items-center gap-2">
        <h3 class="flex items-center gap-1.5 text-[12.5px] font-semibold text-ink-muted">
          <LayoutGrid size={13} class="text-accent" />
          <span>我的组件</span>
        </h3>
        {#if widgets.length > 0}
          <span class="rounded-full bg-panel-alt px-1.5 py-0.5 font-mono text-[10px] text-ink-subtle border border-border">
            {widgets.length}
          </span>
        {/if}
        <span class="text-[11.5px] text-ink-subtle">
          {editing
            ? '拖拽或点按钮调整顺序、尺寸与色调，点「完成」锁定'
            : '点击卡片直接启动或进入'}
        </span>
      </div>

      <div class="flex items-center gap-2.5">
        {#if widgets.length > 0}
          <button
            type="button"
            onclick={onToggleEdit}
            class="inline-flex items-center gap-1 rounded-full border px-2.5 py-0.5 text-[11.5px] font-medium cursor-pointer {editing
              ? 'border-accent/60 bg-accent-soft text-accent'
              : 'border-border bg-panel-alt text-ink-muted hover:border-border-strong hover:text-ink'}"
          >
            {#if editing}
              <Check size={11.5} />
              <span>完成编辑</span>
            {:else}
              <Pencil size={11} />
              <span>编辑布局</span>
            {/if}
          </button>
        {/if}
        <button
          type="button"
          onclick={() => onOpenGallery('external')}
          class="inline-flex items-center gap-1 text-[12px] font-medium text-accent hover:underline cursor-pointer"
        >
          <Plus size={13} />
          <span>添加组件</span>
        </button>
      </div>
    </div>

    {#if widgets.length === 0}
      <div class="wd-glass-card flex flex-wrap items-center justify-between gap-3 rounded-2xl border-dashed px-4 py-4">
        <div class="text-[12.5px] text-ink-muted">
          还没有添加自定义组件。可以把常用的绿色工具、无线外设电量、鼠标锁定急救或内置功能固定到这里。
        </div>
        <div class="flex items-center gap-2">
          <button
            type="button"
            onclick={onToggleEdit}
            class="rounded-full border border-border bg-panel-alt px-3 py-1 text-[12px] text-ink-muted hover:text-ink cursor-pointer"
          >
            退出编辑
          </button>
          <button
            type="button"
            onclick={() => onOpenGallery('external')}
            class="wd-btn-glass-pri inline-flex items-center gap-1 rounded-full px-3.5 py-1 text-[12px] font-medium cursor-pointer"
          >
            <Plus size={12.5} />
            <span>挑选组件</span>
          </button>
        </div>
      </div>
    {:else}
      <div class="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-12 items-stretch">
        {#each widgets as w, idx (w.id)}
          {@const isDragging = dragIndex === idx}
          {@const isDropTarget = editing && dropIndex === idx && dragIndex !== null && dragIndex !== idx}
          {@const title = w.customTitle || defaultTitleFor(w)}
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div
            data-widget={w.kind}
            draggable={editing}
            ondragstart={(e) => handleDragStart(e, idx)}
            ondragover={(e) => handleDragOver(e, idx)}
            ondrop={(e) => handleDrop(e, idx)}
            ondragend={handleDragEnd}
            class="{widgetSizeColClass(w.size)} {w.kind === 'weather' ? 'self-start' : ''} wd-glass-card group relative flex flex-col overflow-hidden rounded-2xl transition-all duration-150 {editing
              ? 'border-dashed border-accent/45'
              : w.kind === 'ext_tool' || w.kind === 'sub_tool' || w.kind === 'native_tool'
                ? 'hover:-translate-y-[1.5px] hover:border-border-strong'
                : 'hover:border-border-strong'} {isDragging ? 'opacity-45 scale-[0.985]' : ''} {isDropTarget
              ? 'ring-2 ring-accent/75 border-accent'
              : ''}"
          >
            {#if editing}
              <div class="flex items-center justify-between gap-1 border-b border-border bg-panel-alt/80 px-2.5 py-1.5">
                <div class="flex items-center gap-0.5">
                  <span
                    class="inline-flex cursor-grab items-center rounded p-0.5 text-ink-subtle hover:text-ink active:cursor-grabbing"
                    title="拖拽排序"
                  >
                    <GripVertical size={12.5} />
                  </span>
                  <button
                    type="button"
                    onclick={() => void appStore.moveDashboardWidget(idx, idx - 1)}
                    disabled={idx === 0}
                    title="前移"
                    class="rounded p-0.5 text-ink-subtle hover:bg-panel hover:text-ink disabled:opacity-25 cursor-pointer"
                  >
                    <ArrowLeft size={11.5} />
                  </button>
                  <button
                    type="button"
                    onclick={() => void appStore.moveDashboardWidget(idx, idx + 1)}
                    disabled={idx === widgets.length - 1}
                    title="后移"
                    class="rounded p-0.5 text-ink-subtle hover:bg-panel hover:text-ink disabled:opacity-25 cursor-pointer"
                  >
                    <ArrowRight size={11.5} />
                  </button>
                </div>

                <div class="wd-seg inline-flex items-center rounded-md p-[2px] text-[10px]">
                  {#each sizeOptions as opt}
                    <button
                      type="button"
                      onclick={() => void appStore.updateDashboardWidget(w.id, { size: opt.id })}
                      class="rounded-[4px] px-1.5 py-[1px] font-medium cursor-pointer {w.size === opt.id
                        ? 'wd-seg-active text-ink'
                        : 'text-ink-subtle hover:text-ink'}"
                    >
                      {opt.label}
                    </button>
                  {/each}
                </div>

                <div class="flex items-center gap-0.5">
                  <button
                    type="button"
                    onclick={() => openCustomize(w)}
                    title="自定义标题与色调"
                    class="rounded p-1 cursor-pointer {customizeId === w.id
                      ? 'bg-accent-soft text-accent'
                      : 'text-ink-subtle hover:bg-panel hover:text-ink'}"
                  >
                    <Palette size={11.5} />
                  </button>
                  <button
                    type="button"
                    onclick={() => void appStore.removeDashboardWidget(w.id, title)}
                    title="从首页移除（不删原工具文件）"
                    class="rounded p-1 text-ink-subtle hover:bg-danger/15 hover:text-danger cursor-pointer"
                  >
                    <Trash2 size={11.5} />
                  </button>
                </div>
              </div>

              {#if customizeId === w.id}
                <div class="space-y-2 border-b border-border bg-surface/65 px-3 py-2 text-[11px]">
                  <div class="flex items-center gap-1.5">
                    <input
                      type="text"
                      bind:value={customTitleDraft}
                      maxlength="60"
                      placeholder={`默认：${defaultTitleFor(w)}`}
                      onblur={() => commitCustomTitle(w)}
                      onkeydown={(e) => {
                        if (e.key === 'Enter') {
                          commitCustomTitle(w);
                          customizeId = null;
                        }
                      }}
                      class="min-w-0 flex-1 rounded-md border border-border bg-panel px-2 py-1 text-[11px] text-ink outline-none focus:border-accent"
                    />
                    <button
                      type="button"
                      onclick={() => {
                        commitCustomTitle(w);
                        customizeId = null;
                      }}
                      class="shrink-0 rounded-md bg-accent-soft px-2 py-1 text-[10.5px] font-medium text-accent cursor-pointer"
                    >
                      确定
                    </button>
                  </div>
                  <div class="flex items-center gap-2 pt-0.5">
                    <span class="mr-0.5 text-[10.5px] text-ink-subtle shrink-0">色调</span>
                    {#each WIDGET_ACCENT_OPTIONS as opt (opt.id)}
                      <button
                        type="button"
                        onclick={() =>
                          void appStore.updateDashboardWidget(w.id, {
                            accent: opt.id as DashboardWidgetAccent,
                          })}
                        title={opt.label}
                        class="h-4 w-4 rounded-full cursor-pointer transition-transform {w.accent === opt.id
                          ? 'scale-105 ring-2 ring-ink ring-offset-1 ring-offset-transparent'
                          : 'opacity-80 hover:opacity-100'}"
                        style="background:{opt.swatch};"
                        aria-label={`色调：${opt.label}`}
                      ></button>
                    {/each}
                  </div>
                </div>
              {/if}
            {/if}

            <!-- ==================== 1. Single External Green Tool Card ==================== -->
            {#if w.kind === 'ext_tool'}
              {@const tool = findExtTool(w.target)}
              {@const pal = paletteFor(w, tool?.name ?? w.target)}
              {#if tool}
                <button
                  type="button"
                  onclick={() => {
                    if (editing) {
                      openCustomize(w);
                      return;
                    }
                    void appStore.launchExternalTool(tool.id);
                  }}
                  disabled={!editing && (!tool.exists || !appStore.inTauri)}
                  title={editing
                    ? '点击自定义标题或色调'
                    : `${tool.name} — ${tool.description}\n${tool.exePath}`}
                  class="flex h-full w-full flex-1 text-left disabled:opacity-55 cursor-pointer {w.size === 'sm'
                    ? 'flex-col justify-between gap-3 p-3.5'
                    : 'items-center justify-between gap-3.5 px-4 py-3.5'}"
                >
                  {#if w.size === 'sm'}
                    <div class="flex w-full items-start justify-between gap-2">
                      <span
                        class="wd-mac-badge flex h-9 w-9 shrink-0 items-center justify-center rounded-[11px] font-mono text-[13px] font-bold tracking-tight"
                        style="background:{tool.exists ? pal.grad : 'var(--bg-track)'};color:{tool.exists ? pal.ink : 'var(--text-subtle)'};"
                      >
                        {toolGlyph(title)}
                      </span>
                      <div class="flex items-center gap-1 pt-0.5 text-ink-subtle group-hover:opacity-0 transition-opacity">
                        {#if tool.runAsAdmin}
                          <span
                            class="inline-flex items-center rounded bg-warn/14 px-1 py-[1px] text-[9.5px] font-medium text-warn"
                            title="默认管理员启动"
                          >
                            UAC
                          </span>
                        {/if}
                        {#if !tool.exists}
                          <span class="rounded bg-danger/15 px-1.5 py-[1px] text-[9.5px] font-medium text-danger">
                            失效
                          </span>
                        {:else}
                          <ArrowUpRight size={13.5} />
                        {/if}
                      </div>
                    </div>
                    <div class="min-w-0">
                      <div class="flex items-center gap-1.5">
                        <span class="truncate text-[13px] font-semibold text-ink group-hover:text-accent transition-colors">
                          {title}
                        </span>
                      </div>
                      <div class="mt-0.5 truncate text-[11.5px] text-ink-muted">
                        {tool.description || exeFileName(tool.exePath)}
                      </div>
                      <div class="mt-1.5 flex items-center justify-between gap-2 text-[10px] text-ink-subtle">
                        <span class="truncate rounded bg-panel-alt px-1.5 py-[1px] border border-border/60">
                          {tool.category}
                        </span>
                        <span class="truncate font-mono opacity-80">{exeFileName(tool.exePath)}</span>
                      </div>
                    </div>
                  {:else}
                    <div class="flex min-w-0 flex-1 items-center gap-3">
                      <span
                        class="wd-mac-badge flex h-10 w-10 shrink-0 items-center justify-center rounded-[12px] font-mono text-[14px] font-bold tracking-tight"
                        style="background:{tool.exists ? pal.grad : 'var(--bg-track)'};color:{tool.exists ? pal.ink : 'var(--text-subtle)'};"
                      >
                        {toolGlyph(title)}
                      </span>
                      <div class="min-w-0 flex-1">
                        <div class="flex flex-wrap items-center gap-1.5">
                          <span class="truncate text-[13.5px] font-semibold text-ink group-hover:text-accent transition-colors">
                            {title}
                          </span>
                          <span class="shrink-0 rounded-full border border-border bg-panel-alt px-2 py-[1px] text-[10px] text-ink-subtle">
                            {tool.category}
                          </span>
                          {#if tool.runAsAdmin}
                            <span class="shrink-0 rounded bg-warn/14 px-1.5 py-[1px] text-[9.5px] font-medium text-warn">
                              管理员
                            </span>
                          {/if}
                          {#if !tool.exists}
                            <span class="shrink-0 rounded bg-danger/15 px-1.5 py-[1px] text-[9.5px] font-medium text-danger">
                              路径失效
                            </span>
                          {/if}
                        </div>
                        <div class="mt-0.5 truncate text-[11.5px] text-ink-muted">
                          {tool.description}
                        </div>
                        <div class="mt-0.5 truncate font-mono text-[10.5px] text-ink-subtle/85">
                          {w.size === 'lg' ? tool.exePath : exeFileName(tool.exePath)}
                        </div>
                      </div>
                    </div>
                    {#if !editing}
                      <span
                        class="shrink-0 inline-flex items-center gap-1 rounded-full border border-border bg-panel-alt px-3 py-1 text-[11.5px] font-medium text-ink transition-opacity group-hover:opacity-0"
                      >
                        <span>启动</span>
                        <ArrowUpRight size={12} />
                      </span>
                    {/if}
                  {/if}
                </button>

                {#if !editing}
                  <div
                    class="absolute right-2.5 flex items-center gap-1 opacity-0 transition-opacity group-hover:opacity-100 focus-within:opacity-100 {w.size === 'sm'
                      ? 'top-2.5'
                      : 'top-1/2 -translate-y-1/2'}"
                  >
                    {#if tool.exists && !tool.runAsAdmin}
                      <button
                        type="button"
                        onclick={() => void appStore.launchExternalTool(tool.id, true)}
                        disabled={!appStore.inTauri}
                        title="以管理员身份启动"
                        class="rounded-md border border-border bg-panel/95 p-1.5 text-ink-muted shadow-xs hover:border-warn/50 hover:text-warn cursor-pointer"
                      >
                        <Shield size={12} />
                      </button>
                    {/if}
                    <button
                      type="button"
                      onclick={() => void api.revealInExplorer(tool.exePath)}
                      disabled={!appStore.inTauri}
                      title="打开所在目录"
                      class="rounded-md border border-border bg-panel/95 p-1.5 text-ink-muted shadow-xs hover:border-border-strong hover:text-ink cursor-pointer"
                    >
                      <FolderOpen size={12} />
                    </button>
                    {#if w.size !== 'sm' && tool.exists}
                      <button
                        type="button"
                        onclick={() => void appStore.launchExternalTool(tool.id)}
                        disabled={!appStore.inTauri}
                        class="inline-flex items-center gap-1 rounded-full border border-accent/50 bg-accent-soft px-3 py-1 text-[11.5px] font-medium text-accent hover:bg-accent hover:text-white cursor-pointer"
                      >
                        <span>启动</span>
                        <ArrowUpRight size={12} />
                      </button>
                    {/if}
                  </div>
                {/if}
              {:else}
                <div class="flex flex-1 flex-col justify-between gap-2 p-3.5 text-[12px]">
                  <div class="flex items-center gap-2 text-ink-subtle">
                    <Box size={15} />
                    <span class="truncate font-medium">绿色工具已从列表移除</span>
                  </div>
                  <div class="flex items-center justify-between text-[11px]">
                    <button
                      type="button"
                      onclick={() => appStore.navigate('toolbox', 'external', '我的便携工具')}
                      class="text-accent hover:underline cursor-pointer"
                    >
                      查看工具箱
                    </button>
                    <button
                      type="button"
                      onclick={() => void appStore.removeDashboardWidget(w.id)}
                      class="text-danger hover:underline cursor-pointer"
                    >
                      移除卡片
                    </button>
                  </div>
                </div>
              {/if}

            <!-- ==================== 2. External Green Tools Group Deck ==================== -->
            {:else if w.kind === 'ext_tools_group'}
              {@const groupList = filterGroupTools(w.target)}
              {@const pal = paletteFor(w, w.target || 'ext_group')}
              <div class="flex flex-1 flex-col justify-between gap-2.5 p-3.5 sm:px-4">
                <div class="flex items-center justify-between gap-2">
                  <div class="flex min-w-0 items-center gap-2">
                    <span
                      class="wd-mac-badge flex h-6 w-6 shrink-0 items-center justify-center rounded-[7px]"
                      style="background:{pal.grad};color:{pal.ink};"
                    >
                      <Box size={12.5} />
                    </span>
                    <span class="truncate text-[13px] font-semibold text-ink">{title}</span>
                    <span class="font-mono text-[10.5px] text-ink-subtle">{groupList.length}</span>
                  </div>
                  {#if !editing}
                    <div class="flex shrink-0 items-center gap-2 text-[11px]">
                      <button
                        type="button"
                        onclick={() => onOpenGallery('external', true)}
                        class="inline-flex items-center gap-0.5 text-ink-muted hover:text-accent cursor-pointer"
                      >
                        <Plus size={11.5} />
                        <span>收录</span>
                      </button>
                      <button
                        type="button"
                        onclick={() => appStore.navigate('toolbox', 'external', '我的便携工具')}
                        class="font-medium text-accent hover:underline cursor-pointer"
                      >
                        管理 →
                      </button>
                    </div>
                  {/if}
                </div>

                {#if groupList.length === 0}
                  <button
                    type="button"
                    onclick={() => !editing && onOpenGallery('external', true)}
                    class="rounded-xl border border-dashed border-border py-5 text-center text-[11.5px] text-ink-subtle hover:border-accent/50 hover:text-accent cursor-pointer"
                  >
                    {w.target.trim()
                      ? `「${w.target.trim()}」分类下暂无工具，点击收录`
                      : '暂未收录绿色工具，点击立即添加'}
                  </button>
                {:else}
                  <div
                    class="grid gap-2 {w.size === 'lg'
                      ? 'grid-cols-2 sm:grid-cols-3 lg:grid-cols-4'
                      : w.size === 'md'
                        ? 'grid-cols-1 sm:grid-cols-2'
                        : 'grid-cols-1'}"
                  >
                    {#each groupList as t (t.id)}
                      {@const tPal = resolveAccentPalette('auto', t.name, { isWarm, isDark })}
                      <button
                        type="button"
                        onclick={() => !editing && void appStore.launchExternalTool(t.id)}
                        disabled={!editing && (!t.exists || !appStore.inTauri)}
                        title={`${t.name}${t.description ? ` — ${t.description}` : ''}\n${t.exePath}`}
                        class="wd-sub-tile group/t flex items-center justify-between gap-2 rounded-[11px] px-2.5 py-2 text-left hover:border-border-strong disabled:opacity-45 cursor-pointer"
                      >
                        <div class="flex min-w-0 items-center gap-2">
                          <span
                            class="flex h-7 w-7 shrink-0 items-center justify-center rounded-[8px] font-mono text-[11px] font-bold"
                            style="background:{t.exists ? tPal.soft : 'var(--bg-track)'};color:{t.exists ? tPal.solid : 'var(--text-subtle)'};"
                          >
                            {toolGlyph(t.name)}
                          </span>
                          <div class="min-w-0">
                            <div class="truncate text-[12px] font-medium text-ink group-hover/t:text-accent transition-colors">
                              {t.name}
                            </div>
                            <div class="truncate text-[10px] text-ink-subtle">
                              {t.exists ? (t.description || t.category) : '路径失效'}
                            </div>
                          </div>
                        </div>
                        <div class="flex shrink-0 items-center gap-1 text-ink-subtle group-hover/t:text-accent">
                          {#if t.runAsAdmin}
                            <Shield size={10.5} class="text-warn" />
                          {/if}
                          <ArrowUpRight size={12} />
                        </div>
                      </button>
                    {/each}
                  </div>
                {/if}
              </div>

            <!-- ==================== 3. WinDeck Feature / Module Shortcut ==================== -->
            {:else if w.kind === 'sub_tool'}
              {@const meta = resolveSubTool(w.target)}
              {@const pal = paletteFor(w, meta?.route ?? w.target)}
              {#if meta}
                <button
                  type="button"
                  onclick={() => {
                    if (editing) {
                      openCustomize(w);
                      return;
                    }
                    appStore.navigate(meta.route, meta.tab, title);
                  }}
                  class="flex h-full w-full flex-1 text-left cursor-pointer {w.size === 'sm'
                    ? 'flex-col justify-between gap-3 p-3.5'
                    : 'items-center justify-between gap-3 px-4 py-3.5'}"
                >
                  {#if w.size === 'sm'}
                    <div class="flex w-full items-center justify-between">
                      {#if meta.route !== 'streaming'}
                        <span
                          class="wd-mac-badge flex h-9 w-9 items-center justify-center rounded-[11px]"
                          style="background:{pal.grad};color:{pal.ink};"
                        >
                          <ModuleIcon route={meta.route} size={16} />
                        </span>
                      {/if}
                      <ArrowRight size={13.5} class="ml-auto text-ink-subtle transition-transform group-hover:translate-x-0.5 group-hover:text-accent" />
                    </div>
                    <div class="min-w-0">
                      <div class="truncate text-[13px] font-semibold text-ink group-hover:text-accent transition-colors">
                        {title}
                      </div>
                      <div class="mt-0.5 line-clamp-2 text-[11px] leading-snug text-ink-muted">
                        {meta.desc}
                      </div>
                    </div>
                  {:else}
                    <div class="flex min-w-0 flex-1 items-center gap-3">
                      {#if meta.route !== 'streaming'}
                        <span
                          class="wd-mac-badge flex h-9 w-9 shrink-0 items-center justify-center rounded-[11px]"
                          style="background:{pal.grad};color:{pal.ink};"
                        >
                          <ModuleIcon route={meta.route} size={16} />
                        </span>
                      {/if}
                      <div class="min-w-0 flex-1">
                        <div class="flex items-center gap-2">
                          <span class="truncate text-[13px] font-semibold text-ink group-hover:text-accent transition-colors">
                            {title}
                          </span>
                          <span class="shrink-0 rounded-full border border-border bg-panel-alt px-2 py-[1px] text-[10px] text-ink-subtle">
                            {meta.groupLabel}
                          </span>
                        </div>
                        <div class="mt-0.5 truncate text-[11.5px] text-ink-muted">{meta.desc}</div>
                      </div>
                    </div>
                    <ArrowRight size={14} class="shrink-0 text-ink-subtle transition-transform group-hover:translate-x-0.5 group-hover:text-accent" />
                  {/if}
                </button>
              {:else}
                <div class="flex flex-1 items-center justify-between gap-2 p-3.5 text-[11.5px] text-ink-subtle">
                  <span>未知功能入口</span>
                  <button
                    type="button"
                    onclick={() => void appStore.removeDashboardWidget(w.id)}
                    class="text-danger hover:underline cursor-pointer"
                  >
                    移除
                  </button>
                </div>
              {/if}

            <!-- ==================== 4. Windows Native Whitelisted Tool ==================== -->
            {:else if w.kind === 'native_tool'}
              {@const nt = resolveNativeTool(w.target)}
              {@const pal = paletteFor(w, nt?.id ?? w.target)}
              {#if nt}
                <button
                  type="button"
                  onclick={() => {
                    if (editing) {
                      openCustomize(w);
                      return;
                    }
                    void appStore.openNativeTool(nt.id, title);
                  }}
                  disabled={!editing && !appStore.inTauri}
                  class="flex h-full w-full flex-1 text-left disabled:opacity-55 cursor-pointer {w.size === 'sm'
                    ? 'flex-col justify-between gap-3 p-3.5'
                    : 'items-center justify-between gap-3 px-4 py-3.5'}"
                >
                  {#if w.size === 'sm'}
                    <div class="flex w-full items-center justify-between">
                      <span
                        class="flex h-9 w-9 items-center justify-center rounded-[11px]"
                        style="background:{pal.soft};color:{pal.solid};"
                      >
                        <Terminal size={15.5} />
                      </span>
                      <ArrowUpRight size={13.5} class="text-ink-subtle group-hover:text-accent" />
                    </div>
                    <div class="min-w-0">
                      <div class="truncate text-[13px] font-semibold text-ink group-hover:text-accent transition-colors">
                        {title}
                      </div>
                      <div class="mt-0.5 truncate font-mono text-[10.5px] text-ink-subtle">
                        {nt.cmd}
                      </div>
                    </div>
                  {:else}
                    <div class="flex min-w-0 flex-1 items-center gap-3">
                      <span
                        class="flex h-9 w-9 shrink-0 items-center justify-center rounded-[11px]"
                        style="background:{pal.soft};color:{pal.solid};"
                      >
                        <Terminal size={15.5} />
                      </span>
                      <div class="min-w-0 flex-1">
                        <div class="flex items-center gap-2">
                          <span class="truncate text-[13px] font-semibold text-ink group-hover:text-accent transition-colors">
                            {title}
                          </span>
                          <span class="truncate font-mono text-[10.5px] text-ink-subtle">{nt.cmd}</span>
                        </div>
                        <div class="mt-0.5 truncate text-[11.5px] text-ink-muted">{nt.desc}</div>
                      </div>
                    </div>
                    <ArrowUpRight size={14} class="shrink-0 text-ink-subtle group-hover:text-accent" />
                  {/if}
                </button>
              {:else}
                <div class="flex flex-1 items-center justify-between gap-2 p-3.5 text-[11.5px] text-ink-subtle">
                  <span>未知系统工具</span>
                  <button
                    type="button"
                    onclick={() => void appStore.removeDashboardWidget(w.id)}
                    class="text-danger hover:underline cursor-pointer"
                  >
                    移除
                  </button>
                </div>
              {/if}

            <!-- ==================== 5. Live Peripheral Battery (BT + 2.4G) ==================== -->
            {:else if w.kind === 'proxy_traffic'}
              {@const pt = proxyTrafficStatus}
              {@const ptRunning = pt?.running ?? false}
              {@const todayTot = (pt?.today.proxyRx ?? 0) + (pt?.today.proxyTx ?? 0)}
              {@const monthTot = (pt?.month.proxyRx ?? 0) + (pt?.month.proxyTx ?? 0)}
              {@const liveRate = (pt?.liveProxyRxBps ?? 0) + (pt?.liveProxyTxBps ?? 0)}
              {@const maxApps = w.size === 'lg' ? 4 : w.size === 'md' ? 3 : 2}
              {@const topApps = (pt?.topLiveApps ?? []).slice(0, maxApps)}
              {@const pal = paletteFor(w, 'proxy_traffic')}
              <div class="flex flex-1 flex-col justify-between gap-2.5 p-3.5 sm:px-4">
                <div class="flex items-center justify-between gap-2">
                  <div class="flex min-w-0 items-center gap-2">
                    <span
                      class="wd-mac-badge flex h-6 w-6 shrink-0 items-center justify-center rounded-[7px]"
                      style="background:{pal.grad};color:{pal.ink};"
                    >
                      <BarChart3 size={13} />
                    </span>
                    <span class="truncate text-[13px] font-semibold text-ink">{title}</span>
                    <span
                      class="shrink-0 rounded-full px-1.5 py-[1px] text-[9.5px] font-medium {ptRunning
                        ? 'bg-ok/15 text-ok'
                        : 'bg-surface text-ink-subtle'}"
                    >
                      {ptRunning ? '记录中' : '已暂停'}
                    </span>
                  </div>
                  {#if !editing}
                    <div class="flex shrink-0 items-center gap-2">
                      <button
                        type="button"
                        onclick={() => void toggleProxyTrafficWidget()}
                        disabled={proxyTrafficBusy || !appStore.inTauri}
                        class="rounded-md border border-border bg-panel px-2 py-0.5 text-[10.5px] font-medium text-ink-muted hover:border-accent hover:text-accent cursor-pointer"
                      >
                        {ptRunning ? '暂停' : '开启'}
                      </button>
                      <button
                        type="button"
                        onclick={() => appStore.navigate('network', 'traffic', '梯子流量统计')}
                        class="text-[11px] font-medium text-accent hover:underline cursor-pointer"
                      >
                        排行 →
                      </button>
                    </div>
                  {/if}
                </div>

                <div class="grid grid-cols-3 gap-2">
                  <div class="wd-sub-tile rounded-[10px] px-2.5 py-1.5">
                    <div class="text-[10px] text-ink-subtle">实时梯子</div>
                    <div class="mt-0.5 truncate font-mono text-[12.5px] font-semibold text-accent tabular-nums">
                      {formatBytes(liveRate)}/s
                    </div>
                  </div>
                  <div class="wd-sub-tile rounded-[10px] px-2.5 py-1.5">
                    <div class="text-[10px] text-ink-subtle">今日消耗</div>
                    <div class="mt-0.5 truncate font-mono text-[12.5px] font-semibold text-ink tabular-nums">
                      {formatBytes(todayTot)}
                    </div>
                  </div>
                  <div class="wd-sub-tile rounded-[10px] px-2.5 py-1.5">
                    <div class="text-[10px] text-ink-subtle">本月累计</div>
                    <div class="mt-0.5 truncate font-mono text-[12.5px] font-semibold text-ink-muted tabular-nums">
                      {formatBytes(monthTot)}
                    </div>
                  </div>
                </div>

                {#if topApps.length > 0}
                  <div class="space-y-1">
                    {#each topApps as app (app.appKey)}
                      {@const appTot = app.proxyRx + app.proxyTx}
                      {@const pct = todayTot > 0 ? Math.min(100, Math.round((appTot / todayTot) * 100)) : 0}
                      <div class="flex items-center gap-2 text-[11px]">
                        <span class="min-w-0 flex-1 truncate font-medium text-ink">{app.appName}</span>
                        <div class="h-1.5 w-16 overflow-hidden rounded-full bg-surface">
                          <div class="h-full rounded-full bg-accent" style="width:{Math.max(4, pct)}%"></div>
                        </div>
                        <span class="w-16 shrink-0 text-right font-mono text-[10.5px] text-ink-muted tabular-nums">
                          {formatBytes(appTot)}
                        </span>
                      </div>
                    {/each}
                  </div>
                {:else}
                  <div class="text-[11px] text-ink-subtle">
                    {ptRunning ? '正在监听代理流量，软件消耗将自动排行' : '点击右上角「开启」开始统计各软件梯子消耗'}
                  </div>
                {/if}
              </div>

            {:else if w.kind === 'peripheral_battery'}
              {@const maxItems = w.size === 'lg' ? 6 : w.size === 'md' ? 4 : 2}
              {@const shown = sortedBatteryDevices(maxItems)}
              {@const totalBat = btDevices.filter((d) => !d.ignored && d.batteryPercent !== null).length}
              {@const pal = paletteFor(w, 'peripheral_battery')}
              <div class="flex flex-1 flex-col justify-between gap-2.5 p-3.5 sm:px-4">
                <div class="flex items-center justify-between gap-2">
                  <div class="flex min-w-0 items-center gap-2">
                    <span
                      class="wd-mac-badge flex h-6 w-6 shrink-0 items-center justify-center rounded-[7px]"
                      style="background:{pal.grad};color:{pal.ink};"
                    >
                      <BatteryFull size={13} />
                    </span>
                    <span class="truncate text-[13px] font-semibold text-ink">{title}</span>
                    {#if btHotplugActive && w.size !== 'sm'}
                      <span class="shrink-0 rounded-full bg-ok/12 px-1.5 py-[1px] text-[9.5px] font-medium text-ok">
                        热插拔
                      </span>
                    {/if}
                  </div>
                  {#if !editing}
                    <div class="flex shrink-0 items-center gap-2">
                      <button
                        type="button"
                        onclick={() => void loadBtStatus(true)}
                        disabled={btLoading || !appStore.inTauri}
                        title="刷新外设电量"
                        class="rounded p-1 text-ink-subtle hover:bg-panel-alt hover:text-ink disabled:opacity-40 cursor-pointer"
                      >
                        <RefreshCw size={11.5} class={btLoading ? 'animate-spin text-accent' : ''} />
                      </button>
                      <button
                        type="button"
                        onclick={() => appStore.navigate('display', 'bluetooth', '无线外设电量')}
                        class="text-[11px] font-medium text-accent hover:underline cursor-pointer"
                      >
                        详情 →
                      </button>
                    </div>
                  {/if}
                </div>

                {#if !btLoadedOnce && btLoading}
                  <div class="py-4 text-center text-[11.5px] text-ink-subtle">正在读取蓝牙与 2.4G 外设电量…</div>
                {:else if shown.length === 0}
                  <div class="rounded-xl border border-dashed border-border py-4 text-center text-[11.5px] text-ink-subtle">
                    {appStore.inTauri ? '暂未检测到带电量的无线外设' : '桌面端连接后实时显示蓝牙 / 2.4G 电量'}
                  </div>
                {:else}
                  <div
                    class="grid gap-2 {w.size === 'lg'
                      ? 'grid-cols-1 sm:grid-cols-2 lg:grid-cols-3'
                      : w.size === 'md'
                        ? 'grid-cols-1 sm:grid-cols-2'
                        : 'grid-cols-1'}"
                  >
                    {#each shown as d (d.id)}
                      {@const pct = Math.max(0, Math.min(100, d.batteryPercent ?? 0))}
                      {@const charging = d.chargingStatus === 'charging' || d.chargingStatus === 'full'}
                      {@const lowAlert = d.isLow && !charging}
                      {@const barColor = charging
                        ? 'var(--status-ok)'
                        : lowAlert
                          ? 'var(--status-danger)'
                          : pct <= 35
                            ? 'var(--status-warn)'
                            : 'var(--status-ok)'}
                      <div class="wd-sub-tile rounded-[10px] px-2.5 py-2">
                        <div class="flex items-center justify-between gap-1.5">
                          <div class="flex min-w-0 items-center gap-1.5">
                            <span class="shrink-0 text-ink-muted">
                              {#if d.kind === 'mouse'}
                                <Mouse size={12.5} />
                              {:else if d.kind === 'keyboard'}
                                <Keyboard size={12.5} />
                              {:else if d.kind === 'audio'}
                                <Headphones size={12.5} />
                              {:else if d.kind === 'gamepad'}
                                <Gamepad2 size={12.5} />
                              {:else if d.kind === 'phone'}
                                <Smartphone size={12.5} />
                              {:else if charging}
                                <BatteryCharging size={12.5} />
                              {:else if pct <= 20}
                                <BatteryLow size={12.5} />
                              {:else}
                                <BatteryMedium size={12.5} />
                              {/if}
                            </span>
                            <span class="truncate text-[11.5px] font-medium text-ink" title={d.name}>
                              {d.name}
                            </span>
                            <span class="shrink-0 rounded bg-panel-alt px-1 py-[0.5px] font-mono text-[9px] text-ink-subtle">
                              {transportTag(d)}
                            </span>
                          </div>
                          <span
                            class="shrink-0 inline-flex items-center gap-0.5 tabular-nums font-mono text-[12px] font-semibold {charging
                              ? 'text-ok'
                              : lowAlert
                                ? 'text-danger'
                                : 'text-ink'}"
                          >
                            {#if charging}
                              <BatteryCharging size={11} />
                            {/if}
                            {d.isApproximate ? '~' : ''}{pct}%
                          </span>
                        </div>
                        <div
                          class="mt-1.5 h-1.5 w-full overflow-hidden rounded-full"
                          style="background:var(--bg-track);"
                        >
                          <div
                            class="h-full rounded-full transition-all duration-300"
                            style="width:{pct}%;background:{barColor};"
                          ></div>
                        </div>
                      </div>
                    {/each}
                  </div>
                  {#if totalBat > shown.length}
                    <div class="text-right text-[10.5px] text-ink-subtle">
                      另有 {totalBat - shown.length} 台设备，点「详情」查看全部
                    </div>
                  {/if}
                {/if}
              </div>

            <!-- ==================== 6. Live Cursor Clip Guard & Unlocker ==================== -->
            {:else if w.kind === 'cursor_guard'}
              {@const enabled = cursorStatus?.config.enabled ?? false}
              {@const clipped = cursorStatus?.snapshot.isClipped ?? false}
              {@const pal = paletteFor(w, 'cursor_guard')}
              <div class="flex flex-1 flex-col justify-between gap-2.5 p-3.5 sm:px-4">
                <div class="flex items-center justify-between gap-2">
                  <button
                    type="button"
                    onclick={() => !editing && appStore.navigate('toolbox', 'cursor', '鼠标锁定抓凶')}
                    class="flex min-w-0 items-center gap-2 text-left cursor-pointer"
                  >
                    <span
                      class="wd-mac-badge flex h-7 w-7 shrink-0 items-center justify-center rounded-[8px]"
                      style="background:{clipped ? 'linear-gradient(180deg, #ff6b6b 0%, #dc2626 100%)' : enabled ? pal.grad : 'var(--bg-track)'};color:{clipped || enabled ? pal.ink : 'var(--text-subtle)'};"
                    >
                      <Crosshair size={13.5} />
                    </span>
                    <div class="min-w-0">
                      <div class="truncate text-[13px] font-semibold text-ink hover:text-accent">
                        {title}
                      </div>
                    </div>
                  </button>
                  <div class="flex shrink-0 items-center gap-2">
                    <span
                      class="rounded-full px-2 py-0.5 text-[10px] font-medium {clipped
                        ? 'bg-danger/15 text-danger animate-pulse'
                        : enabled
                          ? 'bg-ok/14 text-ok'
                          : 'bg-panel-alt text-ink-subtle'}"
                    >
                      {clipped ? '检测到锁定' : enabled ? '监控中' : '未开启'}
                    </span>
                    {#if !editing}
                      <button
                        type="button"
                        role="switch"
                        aria-checked={enabled}
                        aria-label="开关鼠标锁定监控"
                        disabled={!appStore.inTauri || cursorBusy}
                        onclick={() => void toggleCursorGuard()}
                        class="wd-switch relative inline-flex h-[20px] w-[34px] shrink-0 items-center rounded-full p-0.5 transition-colors disabled:opacity-45 cursor-pointer"
                      >
                        <span
                          class="h-[16px] w-[16px] rounded-full bg-white shadow-sm transition-transform duration-200 {enabled ? 'translate-x-3.5' : 'translate-x-0'}"
                        ></span>
                      </button>
                    {/if}
                  </div>
                </div>

                <div class="wd-sub-tile flex items-center justify-between gap-2 rounded-[10px] px-3 py-2 text-[11px]">
                  <div class="min-w-0">
                    {#if clipped && cursorStatus}
                      <div class="truncate font-medium text-danger">
                        锁定范围：{cursorStatus.snapshot.clipRect.width}×{cursorStatus.snapshot.clipRect.height}
                        {cursorStatus.snapshot.suspectProcess ? ` · ${cursorStatus.snapshot.suspectProcess}` : ''}
                      </div>
                    {:else if cursorStatus}
                      <div class="truncate text-ink">
                        活动范围正常 · <span class="font-mono text-ink-muted">{cursorStatus.snapshot.virtualRect.width}×{cursorStatus.snapshot.virtualRect.height}</span>
                      </div>
                      {#if w.size !== 'sm'}
                        <div class="mt-0.5 truncate text-[10px] text-ink-subtle">
                          {enabled ? '后台低开销监控中，自动记录嫌疑窗口快照' : '开启后可在鼠标被框住时自动抓凶并解锁'}
                        </div>
                      {/if}
                    {:else}
                      <div class="truncate text-ink-subtle">等待读取光标范围快照…</div>
                    {/if}
                  </div>
                  {#if !editing}
                    <button
                      type="button"
                      onclick={() => appStore.navigate('toolbox', 'cursor', '鼠标锁定抓凶')}
                      class="shrink-0 font-medium text-accent hover:underline cursor-pointer"
                    >
                      详情 →
                    </button>
                  {/if}
                </div>

                <div class="flex flex-wrap items-center justify-between gap-2">
                  <div class="text-[11px] text-ink-muted">
                    {#if cursorStatus}
                      <span class="tabular-nums">捕获 {cursorStatus.totalDetections}</span>
                      <span class="mx-1 text-ink-subtle">·</span>
                      <span class="tabular-nums">解锁 {cursorStatus.totalUnlocks}</span>
                      {#if w.size !== 'sm' && cursorStatus.hotkeyLabel}
                        <span class="ml-2 rounded border border-border bg-panel-alt px-1.5 py-[1px] font-mono text-[10px] text-ink-subtle">
                          {cursorStatus.hotkeyLabel}
                        </span>
                      {/if}
                    {:else}
                      <span>ClipCursor 抓凶与急救</span>
                    {/if}
                  </div>

                  {#if !editing}
                    <button
                      type="button"
                      onclick={() => void appStore.unlockCursorNow()}
                      disabled={!appStore.inTauri}
                      class="inline-flex items-center gap-1 rounded-full px-3 py-1 text-[11.5px] font-medium disabled:opacity-45 cursor-pointer {clipped
                        ? 'bg-danger text-white'
                        : 'border border-border-strong bg-panel-alt text-ink hover:border-accent/50 hover:text-accent'}"
                    >
                      <Unlock size={11.5} />
                      <span>一键解锁</span>
                    </button>
                  {/if}
                </div>
              </div>

            <!-- ==================== 7. All Fixed Disks Overview ==================== -->
            {:else if w.kind === 'all_disks'}
              {@const disks = extra?.telemetry.disks ?? []}
              {@const pal = paletteFor(w, 'all_disks')}
              <div class="flex flex-1 flex-col justify-between gap-2.5 p-3.5 sm:px-4">
                <div class="flex items-center justify-between gap-2">
                  <div class="flex items-center gap-2 min-w-0">
                    <span
                      class="wd-mac-badge flex h-6 w-6 shrink-0 items-center justify-center rounded-[7px]"
                      style="background:{pal.grad};color:{pal.ink};"
                    >
                      <HardDrive size={12.5} />
                    </span>
                    <span class="truncate text-[13px] font-semibold text-ink">{title}</span>
                  </div>
                  {#if !editing}
                    <button
                      type="button"
                      onclick={() => appStore.navigate('hardware', 'space', '空间占用分析')}
                      class="shrink-0 text-[11px] font-medium text-accent hover:underline cursor-pointer"
                    >
                      空间分析 →
                    </button>
                  {/if}
                </div>

                {#if disks.length === 0}
                  <div class="py-3 text-center text-[11.5px] text-ink-subtle">正在读取磁盘信息…</div>
                {:else}
                  <div
                    class="grid gap-2 {w.size === 'lg'
                      ? 'grid-cols-1 sm:grid-cols-2 lg:grid-cols-4'
                      : w.size === 'md'
                        ? 'grid-cols-1 sm:grid-cols-2'
                        : 'grid-cols-1'}"
                  >
                    {#each disks as d (d.drive)}
                      {@const pct = Math.max(0, Math.min(100, d.usedPercent))}
                      {@const clr =
                        pct > 88
                          ? 'var(--status-danger)'
                          : pct > 75
                            ? 'var(--status-warn)'
                            : 'var(--accent-main)'}
                      <button
                        type="button"
                        disabled={editing || (taskStore.storageDrive !== d.drive && (taskStore.spaceLoading || taskStore.cacheCleaning))}
                        class="wd-sub-tile rounded-[10px] px-2.5 py-2 text-left enabled:cursor-pointer enabled:hover:bg-panel-alt"
                        title={appStore.settings.language === 'en-US' ? `View storage on ${d.drive}` : `查看 ${d.drive} 空间去向`}
                        onclick={() => {
                          if (taskStore.selectStorageDrive(d.drive)) appStore.navigate('hardware', 'space');
                        }}
                      >
                        <div class="flex items-baseline justify-between gap-1.5">
                          <span class="font-mono text-[12px] font-semibold text-ink">
                            {normalizeDriveLabel(d.drive)}
                          </span>
                          <span class="tabular-nums text-[11px] text-ink-muted">
                            剩 <strong class="text-ink">{formatBytes(d.freeBytes)}</strong> / {formatBytes(d.totalBytes)}
                          </span>
                        </div>
                        <div
                          class="mt-1.5 h-1.5 w-full overflow-hidden rounded-full"
                          style="background:var(--bg-track);"
                        >
                          <div
                            class="h-full rounded-full"
                            style="width:{pct}%;background:{clr};"
                          ></div>
                        </div>
                      </button>
                    {/each}
                  </div>
                {/if}
              </div>

            <!-- ==================== 8. Quick Tools (Clipboard / Color / Fonts) ==================== -->
            {:else if w.kind === 'quick_tools'}
              {@const pal = paletteFor(w, 'quick_tools')}
              <div class="flex flex-1 flex-col justify-between gap-2.5 p-3.5 sm:px-4">
                <div class="flex items-center justify-between gap-2">
                  <div class="flex items-center gap-2 min-w-0">
                    <span
                      class="wd-mac-badge flex h-6 w-6 shrink-0 items-center justify-center rounded-[7px]"
                      style="background:{pal.grad};color:{pal.ink};"
                    >
                      <Pipette size={12.5} />
                    </span>
                    <span class="truncate text-[13px] font-semibold text-ink">{title}</span>
                  </div>
                  {#if !editing}
                    <button
                      type="button"
                      onclick={() => appStore.navigate('toolbox', 'utils', '取色与字体')}
                      class="shrink-0 text-[11px] font-medium text-accent hover:underline cursor-pointer"
                    >
                      全部 →
                    </button>
                  {/if}
                </div>

                <div
                  class="grid gap-2 {w.size === 'lg'
                    ? 'grid-cols-2 sm:grid-cols-4'
                    : 'grid-cols-2'}"
                >
                  <button
                    type="button"
                    onclick={() => !editing && void runClipboardQuick('plain')}
                    disabled={!editing && (!appStore.inTauri || quickBusy === 'clip:plain')}
                    class="wd-sub-tile flex items-center gap-2 rounded-[10px] px-2.5 py-2 text-left hover:border-border-strong hover:text-accent disabled:opacity-45 cursor-pointer"
                  >
                    <Clipboard size={13.5} class="shrink-0 text-accent" />
                    <div class="min-w-0">
                      <div class="truncate text-[11.5px] font-medium text-ink">转纯文本</div>
                      {#if w.size !== 'sm'}
                        <div class="truncate text-[10px] text-ink-subtle">清除剪贴板格式</div>
                      {/if}
                    </div>
                  </button>

                  <button
                    type="button"
                    onclick={() => !editing && void runClipboardQuick('clear')}
                    disabled={!editing && (!appStore.inTauri || quickBusy === 'clip:clear')}
                    class="wd-sub-tile flex items-center gap-2 rounded-[10px] px-2.5 py-2 text-left hover:border-border-strong hover:text-danger disabled:opacity-45 cursor-pointer"
                  >
                    <Eraser size={13.5} class="shrink-0 text-warn" />
                    <div class="min-w-0">
                      <div class="truncate text-[11.5px] font-medium text-ink">清空剪贴板</div>
                      {#if w.size !== 'sm'}
                        <div class="truncate text-[10px] text-ink-subtle">隐私一键擦除</div>
                      {/if}
                    </div>
                  </button>

                  <button
                    type="button"
                    onclick={() =>
                      !editing && appStore.navigate('toolbox', 'utils', '屏幕取色器')}
                    class="wd-sub-tile flex items-center gap-2 rounded-[10px] px-2.5 py-2 text-left hover:border-border-strong hover:text-accent cursor-pointer"
                  >
                    <Pipette size={13.5} class="shrink-0 text-ok" />
                    <div class="min-w-0">
                      <div class="truncate text-[11.5px] font-medium text-ink">屏幕取色</div>
                      {#if w.size !== 'sm'}
                        <div class="truncate text-[10px] text-ink-subtle">11×11 物理像素</div>
                      {/if}
                    </div>
                  </button>

                  <button
                    type="button"
                    onclick={() =>
                      !editing && appStore.navigate('toolbox', 'utils', '字体预览')}
                    class="wd-sub-tile flex items-center gap-2 rounded-[10px] px-2.5 py-2 text-left hover:border-border-strong hover:text-accent cursor-pointer"
                  >
                    <Type size={13.5} class="shrink-0 text-ink-muted" />
                    <div class="min-w-0">
                      <div class="truncate text-[11.5px] font-medium text-ink">字体预览</div>
                      {#if w.size !== 'sm'}
                        <div class="truncate text-[10px] text-ink-subtle">已装字体试打</div>
                      {/if}
                    </div>
                  </button>
                </div>
              </div>

            <!-- ==================== 9. Instant Power Actions ==================== -->
            {:else if w.kind === 'power_actions'}
              {@const pal = paletteFor(w, 'power_actions')}
              <div class="flex flex-1 flex-col justify-between gap-2.5 p-3.5 sm:px-4">
                <div class="flex items-center justify-between gap-2">
                  <div class="flex items-center gap-2 min-w-0">
                    <span
                      class="wd-mac-badge flex h-6 w-6 shrink-0 items-center justify-center rounded-[7px]"
                      style="background:{pal.grad};color:{pal.ink};"
                    >
                      <Power size={12.5} />
                    </span>
                    <span class="truncate text-[13px] font-semibold text-ink">{title}</span>
                  </div>
                  {#if !editing}
                    <button
                      type="button"
                      onclick={() => appStore.navigate('schedule')}
                      class="shrink-0 text-[11px] font-medium text-accent hover:underline cursor-pointer"
                    >
                      定时 →
                    </button>
                  {/if}
                </div>

                <div
                  class="grid gap-1.5 {w.size === 'lg'
                    ? 'grid-cols-2 sm:grid-cols-5'
                    : w.size === 'md'
                      ? 'grid-cols-2 sm:grid-cols-3'
                      : 'grid-cols-2'}"
                >
                  {#each powerButtons as pb (pb.action)}
                    {@const armed = confirmPowerKey === pb.action}
                    <button
                      type="button"
                      onclick={() =>
                        !editing && void triggerPowerAction(pb.action, pb.label, pb.confirm)}
                      disabled={!editing && (!appStore.inTauri || !!appStore.busyLabel)}
                      class="flex items-center gap-2 rounded-[10px] px-2.5 py-2 text-left disabled:opacity-45 cursor-pointer border {armed
                        ? 'border-warn/70 bg-warn/15 text-warn'
                        : 'wd-sub-tile hover:border-border-strong'}"
                    >
                      <span class="shrink-0 {armed ? 'text-warn' : 'text-ink-muted'}">
                        {#if pb.action === 'lock'}
                          <Lock size={12.5} />
                        {:else if pb.action === 'display_off'}
                          <MonitorOff size={12.5} />
                        {:else if pb.action === 'sleep' || pb.action === 'hibernate'}
                          <Moon size={12.5} />
                        {:else}
                          <RotateCcw size={12.5} />
                        {/if}
                      </span>
                      <div class="min-w-0">
                        <div class="truncate text-[11.5px] font-medium {armed ? 'text-warn' : 'text-ink'}">
                          {armed ? '再点确认' : pb.label}
                        </div>
                        {#if w.size !== 'sm'}
                          <div class="truncate text-[9.5px] text-ink-subtle">{pb.hint}</div>
                        {/if}
                      </div>
                    </button>
                  {/each}
                </div>
              </div>

            <!-- ==================== 10. System & Hardware Brief ==================== -->
            {:else if w.kind === 'system_brief'}
              {@const pal = paletteFor(w, 'system_brief')}
              <div class="flex flex-1 flex-col justify-between gap-2 p-3.5 sm:px-4">
                <div class="flex items-center justify-between gap-2">
                  <div class="flex items-center gap-2 min-w-0">
                    <span
                      class="wd-mac-badge flex h-6 w-6 shrink-0 items-center justify-center rounded-[7px]"
                      style="background:{pal.grad};color:{pal.ink};"
                    >
                      <Cpu size={12.5} />
                    </span>
                    <span class="truncate text-[13px] font-semibold text-ink">{title}</span>
                  </div>
                  {#if !editing}
                    <button
                      type="button"
                      onclick={() => appStore.navigate('hardware', 'specs', '硬件配置单')}
                      class="shrink-0 text-[11px] font-medium text-accent hover:underline cursor-pointer"
                    >
                      配置单 →
                    </button>
                  {/if}
                </div>

                {#if ov}
                  <div class="space-y-1.5 text-[11.5px]">
                    <div class="truncate font-medium text-ink" title={ov.cpuName}>{ov.cpuName}</div>
                    {#if extra?.telemetry.gpuNames.length}
                      <div class="truncate text-[11px] text-ink-muted" title={extra.telemetry.gpuNames.join(' · ')}>
                        GPU：{extra.telemetry.gpuNames[0]}{extra.telemetry.gpuNames.length > 1 ? ` 等 ${extra.telemetry.gpuNames.length} 块` : ''}
                      </div>
                    {/if}
                    <div class="flex flex-wrap items-center gap-1.5 pt-0.5 text-[10.5px]">
                      <span class="rounded-full border border-border bg-panel-alt px-2 py-[1px] text-ink-muted">
                        运行 {formatUptime(ov.uptimeSecs)}
                      </span>
                      <span class="rounded-full border border-border bg-panel-alt px-2 py-[1px] {ov.power.supportsS3 ? 'text-ok' : 'text-ink-subtle'}">
                        S3 {ov.power.supportsS3 ? '支持' : '无'}
                      </span>
                      <span class="rounded-full border border-border bg-panel-alt px-2 py-[1px] text-ink-muted">
                        快启 {ov.power.fastStartupEnabled === null ? '?' : ov.power.fastStartupEnabled ? '开' : '关'}
                      </span>
                      {#if !isSimple || w.size !== 'sm'}
                        <span class="rounded-full border border-border bg-panel-alt px-2 py-[1px] text-ink-muted">
                          RDP {ov.power.rdpEnabled === null ? '?' : ov.power.rdpEnabled ? '开' : '关'}
                        </span>
                      {/if}
                      <button
                        type="button"
                        onclick={() => !editing && appStore.navigate('audit')}
                        class="inline-flex items-center gap-1 rounded-full border border-border bg-panel-alt px-2 py-[1px] font-mono text-ink-muted hover:text-accent cursor-pointer"
                      >
                        <History size={10} />
                        {ov.auditCount} / {ov.snapshotCount}
                      </button>
                    </div>
                  </div>
                {:else}
                  <div class="py-3 text-[11.5px] text-ink-subtle">等待本地引擎状态…</div>
                {/if}
              </div>

            {:else if w.kind === 'mijia'}
              {#await import('./MijiaWidget.svelte') then { default: MijiaWidget }}
                <MijiaWidget title={w.customTitle} {editing} accent={paletteFor(w, 'mijia').solid} />
              {:catch}
                <p class="p-4 text-[12px] text-ink-muted" role="alert">{appStore.settings.language === 'en-US' ? 'Could not load this widget. Reopen Home to retry.' : '组件加载失败，请重新进入首页。'}</p>
              {/await}
            {:else if w.kind === 'weather'}
              <WeatherWidget widget={w} {editing} accent={paletteFor(w, 'weather').solid} />

            <!-- ==================== 11. Calendar & Festivals ==================== -->
            {:else if w.kind === 'calendar'}
              {@const pal = paletteFor(w, 'calendar')}
              <CalendarWidget size={w.size} title={title} palette={pal} {editing} />

            <!-- ==================== 12. Pinned Favorites Grid ==================== -->
            {:else if w.kind === 'favorites_grid'}
              <div class="flex flex-1 flex-col justify-between gap-2.5 p-3.5 sm:px-4">
                <div class="flex items-center justify-between gap-2">
                  <div class="flex items-center gap-1.5 min-w-0">
                    <Star size={14} class="shrink-0 text-warn" fill="currentColor" />
                    <span class="truncate text-[13px] font-semibold text-ink">{title}</span>
                    <span class="font-mono text-[10.5px] text-ink-subtle">{appStore.favorites.length}</span>
                  </div>
                  <span class="text-[10.5px] text-ink-subtle">在各功能页点 ★ 收藏</span>
                </div>

                {#if appStore.favorites.length === 0}
                  <div class="rounded-xl border border-dashed border-border py-4 text-center text-[11.5px] text-ink-subtle">
                    暂无星标收藏页，前往任意模块点击右上角「收藏」即可同步显示
                  </div>
                {:else}
                  <div
                    class="grid gap-2 {w.size === 'lg'
                      ? 'grid-cols-2 sm:grid-cols-4'
                      : w.size === 'md'
                        ? 'grid-cols-1 sm:grid-cols-2'
                        : 'grid-cols-1'}"
                  >
                    {#each appStore.favorites as fav (fav.id)}
                      <div class="wd-sub-tile group/f flex items-center justify-between gap-1.5 rounded-[10px] px-2.5 py-2 hover:border-border-strong">
                        <button
                          type="button"
                          onclick={() => !editing && appStore.navigate(fav.route, fav.tab, fav.label)}
                          class="flex min-w-0 flex-1 items-center gap-2 text-left cursor-pointer"
                        >
                          <ModuleIcon route={fav.route} size={13.5} class="shrink-0 text-accent" />
                          <div class="min-w-0">
                            <div class="truncate text-[12px] font-medium text-ink group-hover/f:text-accent">
                              {fav.label}
                            </div>
                            <div class="truncate text-[10px] text-ink-subtle">{fav.desc}</div>
                          </div>
                        </button>
                        {#if !editing}
                          <button
                            type="button"
                            onclick={() => void appStore.toggleFavorite(fav)}
                            title="取消收藏"
                            class="rounded p-0.5 text-ink-subtle opacity-0 transition-opacity hover:text-danger group-hover/f:opacity-100 cursor-pointer"
                          >
                            <X size={11} />
                          </button>
                        {/if}
                      </div>
                    {/each}
                  </div>
                {/if}
              </div>

            <!-- ==================== 13. Local SQLite Memo Note ==================== -->
            {:else if w.kind === 'note'}
              {@const pal = paletteFor(w, 'note')}
              <div class="flex flex-1 flex-col gap-2 p-3.5 sm:px-4">
                <div class="flex items-center justify-between gap-2">
                  <div class="flex min-w-0 items-center gap-1.5">
                    <span
                      class="flex h-6 w-6 shrink-0 items-center justify-center rounded-[7px]"
                      style="background:{pal.soft};color:{pal.solid};"
                    >
                      <StickyNote size={12.5} />
                    </span>
                    <span class="truncate text-[13px] font-semibold text-ink">{title}</span>
                  </div>
                  {#if !editing}
                    {#if editingNoteId === w.id}
                      <button
                        type="button"
                        onclick={() => saveNoteEdit(w)}
                        class="inline-flex items-center gap-0.5 rounded-full bg-accent-soft px-2 py-0.5 text-[10.5px] font-medium text-accent cursor-pointer"
                      >
                        <Check size={10.5} />
                        <span>保存</span>
                      </button>
                    {:else}
                      <button
                        type="button"
                        onclick={() => startNoteEdit(w)}
                        title="编辑便签内容"
                        class="rounded p-1 text-ink-subtle opacity-60 hover:bg-panel-alt hover:text-ink hover:opacity-100 cursor-pointer"
                      >
                        <Pencil size={11} />
                      </button>
                    {/if}
                  {/if}
                </div>

                {#if editingNoteId === w.id && !editing}
                  <textarea
                    bind:value={noteDraft}
                    rows={w.size === 'sm' ? 4 : 3}
                    maxlength="2000"
                    placeholder="写下常用命令、端口备注或待办…（Ctrl+Enter 保存）"
                    onblur={() => saveNoteEdit(w)}
                    onkeydown={(e) => {
                      if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
                        e.preventDefault();
                        saveNoteEdit(w);
                      } else if (e.key === 'Escape') {
                        editingNoteId = null;
                      }
                    }}
                    class="w-full flex-1 resize-none rounded-lg border border-accent/50 bg-panel-alt px-2.5 py-2 text-[12px] leading-relaxed text-ink outline-none"
                  ></textarea>
                {:else}
                  <button
                    type="button"
                    onclick={() => startNoteEdit(w)}
                    class="flex w-full flex-1 items-start rounded-lg px-0.5 py-0.5 text-left text-[12px] leading-relaxed whitespace-pre-wrap break-words cursor-text {w.noteText?.trim()
                      ? 'text-ink-muted hover:text-ink'
                      : 'text-ink-subtle/75 italic'}"
                  >
                    {w.noteText?.trim() || '点击记录常用命令、端口备注或待办（仅存本地数据库）…'}
                  </button>
                {/if}
              </div>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
  </div>
{/if}
