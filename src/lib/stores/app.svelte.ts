import { invoke } from '@tauri-apps/api/core';
import { defaultCheckSeconds } from '../update-interval';
import type { QuietPolicy, PaletteState } from '../quietshift-state';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { api, formatApiError, isTauriRuntime } from '../api';
import { decorationFor } from '../seasonal';
import { getModuleMeta, MODULES } from '../catalog';
import { applyAppLanguage, destroyI18n, normalizeLanguage } from '../i18n';
import {
  resolveFeatureLocation,
  type FeatureResolution,
  type PrimaryHubId,
} from '../navigation';
import {
  createDefaultDashboardLayout,
  DEFAULT_DASHBOARD_SECTION_ORDER,
} from '../widgets';
import type {
  ActionSpec,
  AppLanguage,
  AppSettings,
  AuditEntry,
  BluetoothGuardTick,
  CpuGuardConfig,
  CpuGuardTick,
  CursorGuardTick,
  DashboardLayoutConfig,
  DashboardSectionId,
  DashboardWidgetAccent,
  DashboardWidgetItem,
  DashboardWidgetKind,
  DashboardWidgetSize,
  ElevationStatus,
  ExternalToolEntry,
  FavoriteItem,
  GlassTint,
  HistoryItem,
  IpGuardConfig,
  IpGuardTick,
  KeepAwakeMode,
  MemoryGuardConfig,
  MemoryGuardTick,
  NativeToolId,
  ProxyTrafficConfig,
  ProxyTrafficTick,
  RouteId,
  SystemOverview,
  UiMode,
  UpdateCheckResult,
  UpdateOverviewStatus,
  WindowBackdrop,
} from '../types';

// Older profiles can reference retired pages in history and favorites.
function currentPages<T extends FavoriteItem | HistoryItem>(items: T[]): T[] {
  return items.filter(item => MODULES.some(m => m.id === item.route)).map(item => {
    // Older snapshots store the previous streaming title and promotional copy.
    if (item.route !== 'streaming') return item;
    const { label, shortDesc } = getModuleMeta(item.route);
    return 'desc' in item ? { ...item, label, desc: shortDesc } : { ...item, label };
  });
}

export interface ToastItem {
  id: number;
  kind: 'info' | 'ok' | 'warn' | 'error';
  message: string;
}

const DEFAULT_SETTINGS: AppSettings = {
  theme: 'system',
  glassTint: 'dusk',
  decorationMode: 'auto',
  windowBackdrop: 'acrylic',
  uiMode: 'simple',
  language: 'zh-CN',
  closeToTray: true,
  destroyWebviewOnClose: true,
  elevationMode: 'window',
  elevationTtlSecs: 300,
  lanApiEnabled: false,
  lanApiPort: 17390,
  autoCheckUpdates: true,
  backgroundDownloadOptIn: false,
  updateCheckIntervalSeconds: defaultCheckSeconds,
};

const DEFAULT_ELEVATION: ElevationStatus = {
  active: false,
  isSelfElevated: false,
  mode: 'window',
  ttlSecs: 300,
  remainingSecs: 0,
  workerPid: null,
  actionsExecuted: 0,
};

class AppStore {
  readonly inTauri = isTauriRuntime();

  activeRoute = $state<RouteId>('overview');
  activeTab = $state<string | null>(null);
  resolvedTab = $state<string | null>(null);
  activeHub = $state<PrimaryHubId | null>(null);
  lastHubId = $state<PrimaryHubId | null>(null);
  advancedExpanded = $state(false);
  tabRequestNonce = $state(0);
  paletteOpen = $state(false);
  paletteRestore: PaletteState | null = null;
  // This is the mounted view's tab, independent of a one-shot navigation request.
  visibleTab: string | null = null;
  quiet = $state<QuietPolicy | null>(null);
  private unlistenQuiet: UnlistenFn | null = null;
  private quietRead = 0;

  async readQuiet() {
    if (!this.inTauri) return;
    const request = ++this.quietRead;
    const next = await invoke<QuietPolicy>('quietshift_status');
    if (request !== this.quietRead) return;
    this.quiet = next;
    if (this.quiet.managed) {
      this.lastUpdateCheck = null;
      this.updateStatus = null;
      this.updateAutoApply = false;
      if (this.autoUpdateTimer) clearTimeout(this.autoUpdateTimer);
    }
  }

  async chooseQuiet(enabled: boolean) {
    if (!this.inTauri) return;
    try {
      await invoke('quietshift_choose', { enabled });
      await this.readQuiet();
      if (!this.quiet?.managed) {
        await this.refreshUpdateOverview();
        if (!enabled && this.settings.autoCheckUpdates) void this.runSilentUpdateCheck();
      }
    } catch {
      this.pushToast('warn', this.settings.language === 'en-US'
        ? 'Wait for the current update to finish, then try again.' : '请等当前更新任务结束后再试。');
    }
  }
  loading = $state(false);
  busyLabel = $state<string | null>(null);

  overview = $state<SystemOverview | null>(null);
  settings = $state<AppSettings>({ ...DEFAULT_SETTINGS });
  today = $state.raw(new Date());
  decoration = $derived(decorationFor(this.today, this.settings.decorationMode));
  elevation = $state<ElevationStatus>({ ...DEFAULT_ELEVATION });
  actions = $state<ActionSpec[]>([]);
  audits = $state<AuditEntry[]>([]);
  favorites = $state<FavoriteItem[]>([]);
  dashboardLayout = $state<DashboardLayoutConfig>(createDefaultDashboardLayout());
  weatherIntro = $state(false);
  history = $state<HistoryItem[]>([]);
  externalTools = $state<ExternalToolEntry[]>([]);
  toasts = $state<ToastItem[]>([]);
  lastUpdateCheck = $state<UpdateCheckResult | null>(null);
  updateStatus = $state<UpdateOverviewStatus | null>(null);
  updateAutoApply = $state(false);
  updateApplyBusy = $state(false);
  /** One-shot history cursor when following a Windows event into the memory panel. */
  commitIncidentAt: number | null = null;
  memTick = $state<MemoryGuardTick | null>(null);
  cpuTick = $state<CpuGuardTick | null>(null);
  cpuCfg = $state<CpuGuardConfig | null>(null);
  cursorTick = $state<CursorGuardTick | null>(null);
  btTick = $state<BluetoothGuardTick | null>(null);
  ipTick = $state<IpGuardTick | null>(null);
  proxyTrafficTick = $state<ProxyTrafficTick | null>(null);
  proxyTrafficCfg = $state<ProxyTrafficConfig | null>(null);
  nativeBackdropActive = $state(false);
  resolvedTheme = $state<'light' | 'dark'>('dark');

  private btHotplugConsumers = 0;
  private btHotplugTimer: ReturnType<typeof setTimeout> | null = null;
  private widgetSaveSeq = 0;

  private toastSeq = 0;
  private auditFetchSeq = 0;
  private lastAuditModuleFilter: string | undefined = undefined;
  private lastAuditQuery: string | undefined = undefined;
  private autoUpdateCheckedOnce = false;
  private countdownTimer: ReturnType<typeof setInterval> | null = null;
  private unlistenNav: UnlistenFn | null = null;
  private unlistenWeatherCity: UnlistenFn | null = null;
  private unlistenMemTick: UnlistenFn | null = null;
  private unlistenMemCfg: UnlistenFn | null = null;
  private unlistenCpuTick: UnlistenFn | null = null;
  private unlistenCpuCfg: UnlistenFn | null = null;
  private unlistenCursorTick: UnlistenFn | null = null;
  private unlistenBtTick: UnlistenFn | null = null;
  private unlistenIpTick: UnlistenFn | null = null;
  private unlistenIpCfg: UnlistenFn | null = null;
  private unlistenProxyTrafficTick: UnlistenFn | null = null;
  private unlistenProxyTrafficCfg: UnlistenFn | null = null;
  private unlistenUpdateState: UnlistenFn | null = null;
  private unlistenElevChanged: UnlistenFn | null = null;
  private unlistenKeepAwake: UnlistenFn | null = null;
  private unlistenSceneApplied: UnlistenFn | null = null;
  private autoUpdateTimer: ReturnType<typeof setTimeout> | null = null;
  private lastMemEventId = '';
  private lastIpEventId = '';
  private lastCursorEventId = '';
  private lastBtEventId = '';
  private lastProxyQuotaAlert = '';
  private ipNotifyToast = true;

  get currentLocation(): FeatureResolution {
    if (this.activeHub) {
      return { hub: null, feature: null, advanced: null };
    }
    return resolveFeatureLocation(this.activeRoute, this.resolvedTab, this.lastHubId);
  }

  get isFocusedDetail(): boolean {
    if (this.activeHub !== null) return false;
    if (this.activeRoute === 'overview' || this.activeRoute === 'settings') return false;
    const loc = this.currentLocation;
    return loc.hub !== null || Boolean(loc.advanced?.focusedSingleTab);
  }

  openHub(hubId: PrimaryHubId) {
    this.activeHub = hubId;
    this.lastHubId = hubId;
    this.paletteOpen = false;
  }

  navigate(
    route: RouteId,
    tab: string | null = null,
    labelOverride?: string,
    fromHub: PrimaryHubId | null = null,
  ) {
    this.activeHub = null;
    this.activeRoute = route;
    this.activeTab = tab;
    this.resolvedTab = tab;
    if (fromHub !== null) {
      this.lastHubId = fromHub;
    } else if (route === 'overview' || route === 'settings') {
      this.lastHubId = null;
    } else {
      const resolved = resolveFeatureLocation(route, tab, null);
      this.lastHubId = resolved.hub?.id ?? null;
      if (resolved.advanced) {
        this.advancedExpanded = true;
      }
    }
    if (tab !== null) {
      this.tabRequestNonce += 1;
    }
    this.paletteOpen = false;
    if (this.inTauri) {
      if (route !== 'overview' || tab) {
        const loc = resolveFeatureLocation(route, tab, this.lastHubId);
        const meta = getModuleMeta(route);
        const lbl = labelOverride || loc.feature?.title || loc.advanced?.label || meta.label;
        void api
          .recordHistory(route, tab, lbl)
          .then((h) => (this.history = currentPages(h)))
          .catch(() => {});
      }
      if (route === 'audit') {
        void this.refreshAudits();
      } else if (route === 'overview') {
        void this.refreshOverview();
      }
    }
  }

  syncCurrentTab(route: RouteId, tab: string | null) {
    if (this.activeRoute === route && this.activeHub === null) {
      this.resolvedTab = tab;
    }
  }

  returnToParentHub(): boolean {
    if (this.activeHub !== null) return false;
    if (this.activeRoute === 'overview' || this.activeRoute === 'settings') return false;
    const loc = this.currentLocation;
    if (loc.hub) {
      this.openHub(loc.hub.id);
      return true;
    }
    if (loc.advanced) {
      this.navigate('overview');
      return true;
    }
    return false;
  }

  applyDeepLink(raw: string) {
    const trimmed = raw.trim();
    if (!trimmed) return;
    const [routePart, tabPart] = trimmed.split(':');
    const valid = MODULES.find((m) => m.id === routePart);
    if (valid) {
      this.navigate(valid.id, tabPart || null);
    }
  }

  consumeTabFor(route: RouteId): string | null {
    if (this.activeRoute === route && this.activeTab) {
      const t = this.activeTab;
      this.activeTab = null;
      return t;
    }
    return null;
  }

  isFavorite(route: RouteId, tab: string | null = null): boolean {
    const id = tab ? `${route}:${tab}` : route;
    return this.favorites.some((f) => f.id === id);
  }

  async toggleFavorite(item: { route: RouteId; tab?: string | null; label: string; desc: string }) {
    const tab = item.tab ?? null;
    const id = tab ? `${item.route}:${tab}` : item.route;
    const exists = this.favorites.some((f) => f.id === id);
    const next = exists
      ? this.favorites.filter((f) => f.id !== id)
      : [...this.favorites, { id, route: item.route, tab, label: item.label, desc: item.desc }];
    this.favorites = next;
    if (this.inTauri) {
      try {
        this.favorites = await api.saveFavorites(next);
      } catch (err) {
        this.pushToast('error', `保存收藏失败：${formatApiError(err)}`);
        return;
      }
    }
    this.pushToast('info', exists ? `已取消收藏「${item.label}」` : `已收藏「${item.label}」到首页常用`);
  }

  async moveFavorite(index: number, delta: -1 | 1) {
    const target = index + delta;
    if (target < 0 || target >= this.favorites.length) return;
    const copy = [...this.favorites];
    const [moved] = copy.splice(index, 1);
    copy.splice(target, 0, moved);
    this.favorites = copy;
    if (this.inTauri) {
      try {
        this.favorites = await api.saveFavorites(copy);
      } catch {
        // ignore
      }
    }
  }

  async refreshExternalTools() {
    if (!this.inTauri) return;
    try {
      this.externalTools = await api.listExternalTools();
    } catch {
      // ignore
    }
  }

  private normalizeLocalLayout(raw: Partial<DashboardLayoutConfig> | null | undefined): DashboardLayoutConfig {
    const known = DEFAULT_DASHBOARD_SECTION_ORDER;
    const order: DashboardSectionId[] = [];
    for (const s of raw?.sectionOrder ?? []) {
      if (known.includes(s) && !order.includes(s)) order.push(s);
    }
    if (order.length === known.length - 1 && !raw?.hiddenSections?.length &&
        order.every((item, i) => item === known[i + 1])) order.unshift(known[0]);
    for (const s of known) {
      if (!order.includes(s)) order.push(s);
    }
    const hidden: DashboardSectionId[] = [];
    for (const s of raw?.hiddenSections ?? []) {
      if (known.includes(s) && !hidden.includes(s)) hidden.push(s);
    }
    return {
      sectionOrder: order,
      hiddenSections: hidden,
      widgets: Array.isArray(raw?.widgets) ? raw.widgets : [],
    };
  }

  async refreshDashboardLayout() {
    if (!this.inTauri) return;
    try {
      const layout = await api.getDashboardLayout();
      this.dashboardLayout = this.normalizeLocalLayout(layout);
    } catch {
      // ignore
    }
  }

  async saveDashboardLayout(next: DashboardLayoutConfig, silent = true): Promise<boolean> {
    const normalized = this.normalizeLocalLayout(next);
    this.dashboardLayout = normalized;
    if (!this.inTauri) {
      if (!silent) this.pushToast('ok', '首页布局已更新');
      return true;
    }
    const seq = ++this.widgetSaveSeq;
    try {
      const saved = await api.saveDashboardLayout(normalized);
      if (seq === this.widgetSaveSeq) {
        this.dashboardLayout = this.normalizeLocalLayout(saved);
      }
      if (!silent) this.pushToast('ok', '首页自定义布局已保存');
      return true;
    } catch (err) {
      this.pushToast('error', `保存首页布局失败：${formatApiError(err)}`);
      return false;
    }
  }

  private nextWidgetId(): string {
    if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
      return `dw_${crypto.randomUUID().replace(/-/g, '')}`;
    }
    return `dw_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 10)}`;
  }

  async addDashboardWidget(input: {
    kind: DashboardWidgetKind;
    target?: string;
    size?: DashboardWidgetSize;
    accent?: DashboardWidgetAccent;
    customTitle?: string | null;
    noteText?: string | null;
    toastLabel?: string;
  }): Promise<boolean> {
    if (this.dashboardLayout.widgets.length >= 48) {
      this.pushToast('warn', '首页自定义组件最多支持 48 个');
      return false;
    }
    const item: DashboardWidgetItem = {
      id: this.nextWidgetId(),
      kind: input.kind,
      target: (input.target ?? '').trim(),
      size: input.size ?? 'sm',
      accent: input.accent ?? 'auto',
      customTitle: input.customTitle?.trim() || null,
      noteText: input.noteText ?? (input.kind === 'note' ? '' : null),
    };
    const hiddenSections = this.dashboardLayout.hiddenSections.filter((s) => s !== 'widgets');
    const ok = await this.saveDashboardLayout(
      {
        ...this.dashboardLayout,
        hiddenSections,
        widgets: [...this.dashboardLayout.widgets, item],
      },
      true,
    );
    if (ok && input.toastLabel) {
      this.pushToast('ok', `已将「${input.toastLabel}」添加到首页`);
    }
    return ok;
  }

  async removeDashboardWidget(id: string, toastLabel?: string) {
    const nextWidgets = this.dashboardLayout.widgets.filter((w) => w.id !== id);
    const ok = await this.saveDashboardLayout(
      { ...this.dashboardLayout, widgets: nextWidgets },
      true,
    );
    if (ok && toastLabel) {
      this.pushToast('info', `已从首页移除「${toastLabel}」`);
    }
  }

  async updateDashboardWidget(
    id: string,
    patch: Partial<Omit<DashboardWidgetItem, 'id' | 'kind'>>,
  ) {
    const nextWidgets = this.dashboardLayout.widgets.map((w) =>
      w.id === id ? { ...w, ...patch } : w,
    );
    await this.saveDashboardLayout({ ...this.dashboardLayout, widgets: nextWidgets }, true);
  }

  async moveDashboardWidget(fromIndex: number, toIndex: number) {
    const list = this.dashboardLayout.widgets;
    if (
      fromIndex === toIndex ||
      fromIndex < 0 ||
      toIndex < 0 ||
      fromIndex >= list.length ||
      toIndex >= list.length
    ) {
      return;
    }
    const copy = [...list];
    const [moved] = copy.splice(fromIndex, 1);
    copy.splice(toIndex, 0, moved);
    await this.saveDashboardLayout({ ...this.dashboardLayout, widgets: copy }, true);
  }

  isExternalToolPinned(toolId: string): boolean {
    return this.dashboardLayout.widgets.some(
      (w) => w.kind === 'ext_tool' && w.target === toolId,
    );
  }

  async togglePinExternalTool(tool: ExternalToolEntry) {
    const existing = this.dashboardLayout.widgets.find(
      (w) => w.kind === 'ext_tool' && w.target === tool.id,
    );
    if (existing) {
      await this.removeDashboardWidget(existing.id, tool.name);
    } else {
      await this.addDashboardWidget({
        kind: 'ext_tool',
        target: tool.id,
        size: 'sm',
        accent: 'auto',
        toastLabel: tool.name,
      });
    }
  }

  async moveDashboardSection(id: DashboardSectionId, delta: -1 | 1) {
    const order = [...this.dashboardLayout.sectionOrder];
    const idx = order.indexOf(id);
    const target = idx + delta;
    if (idx < 0 || target < 0 || target >= order.length) return;
    const [moved] = order.splice(idx, 1);
    order.splice(target, 0, moved);
    await this.saveDashboardLayout({ ...this.dashboardLayout, sectionOrder: order }, true);
  }

  async toggleDashboardSection(id: DashboardSectionId) {
    const exists = this.dashboardLayout.hiddenSections.includes(id);
    const hiddenSections = exists
      ? this.dashboardLayout.hiddenSections.filter((s) => s !== id)
      : [...this.dashboardLayout.hiddenSections, id];
    await this.saveDashboardLayout({ ...this.dashboardLayout, hiddenSections }, true);
  }

  async resetDashboardLayout(clearWidgets = false) {
    const base = createDefaultDashboardLayout();
    const ok = await this.saveDashboardLayout(
      {
        ...base,
        widgets: clearWidgets ? [] : this.dashboardLayout.widgets,
      },
      true,
    );
    if (ok) {
      this.pushToast('info', clearWidgets ? '已清空首页自定义组件并恢复默认布局' : '已恢复默认区块顺序与显示状态');
    }
  }

  acquireBtHotplug() {
    this.btHotplugConsumers += 1;
    if (this.btHotplugTimer) {
      clearTimeout(this.btHotplugTimer);
      this.btHotplugTimer = null;
    }
    if (this.inTauri && this.btHotplugConsumers === 1) {
      void api.setBluetoothPanelActive(true).catch(() => {});
    }
  }

  releaseBtHotplug() {
    this.btHotplugConsumers = Math.max(0, this.btHotplugConsumers - 1);
    if (!this.inTauri || this.btHotplugConsumers > 0) return;
    if (this.btHotplugTimer) clearTimeout(this.btHotplugTimer);
    // Defer deactivation briefly so route transitions between Overview and BluetoothPanel never race.
    this.btHotplugTimer = setTimeout(() => {
      this.btHotplugTimer = null;
      if (this.btHotplugConsumers === 0 && this.inTauri) {
        void api.setBluetoothPanelActive(false).catch(() => {});
      }
    }, 120);
  }

  async launchExternalTool(id: string, forceAdmin?: boolean) {
    if (!this.inTauri) return;
    try {
      const name = await api.launchExternalTool(id, forceAdmin);
      this.pushToast('ok', `已启动：${name}`);
    } catch (err) {
      this.pushToast('error', formatApiError(err));
    }
  }

  async createDesktopShortcut(route: RouteId, tab?: string | null, labelOverride?: string) {
    if (!this.inTauri) return;
    const meta = getModuleMeta(route);
    const label = labelOverride || meta.label;
    const target = tab ? `${route}:${tab}` : route;
    try {
      await api.createDesktopShortcut(
        `WinDeck - ${label}`,
        target,
        `直达 WinDeck「${label}」`,
      );
      this.pushToast('ok', `已在桌面创建快捷方式「WinDeck - ${label}」`);
    } catch (err) {
      this.pushToast('error', `创建快捷方式失败：${formatApiError(err)}`);
    }
  }

  pushToast(kind: ToastItem['kind'], message: string) {
    const id = ++this.toastSeq;
    this.toasts = [...this.toasts, { id, kind, message }];
    setTimeout(() => {
      this.toasts = this.toasts.filter((t) => t.id !== id);
    }, 3800);
  }

  applyTheme(
    theme: AppSettings['theme'],
    glassTint: GlassTint = this.settings.glassTint ?? 'dusk',
    windowBackdrop: WindowBackdrop = this.settings.windowBackdrop ?? 'acrylic',
  ) {
    if (typeof document === 'undefined') return;
    const prefersDark =
      typeof window !== 'undefined' &&
      window.matchMedia('(prefers-color-scheme: dark)').matches;
    const normalizedTheme: AppSettings['theme'] =
      theme === 'light' || theme === 'dark' || theme === 'system' ? theme : 'dark';
    const resolved: 'light' | 'dark' =
      normalizedTheme === 'system' ? (prefersDark ? 'dark' : 'light') : normalizedTheme;
    this.resolvedTheme = resolved;
    const el = document.documentElement;
    el.setAttribute('data-theme', resolved);
    el.setAttribute('data-glass-tint', glassTint);
    el.setAttribute('data-backdrop', windowBackdrop);
    el.setAttribute(
      'data-backdrop-native',
      this.nativeBackdropActive && windowBackdrop !== 'solid' ? '1' : '0',
    );
    try {
      if (normalizedTheme === 'system') {
        window.localStorage.removeItem('windeck_theme');
      } else {
        window.localStorage.setItem('windeck_theme', normalizedTheme);
      }
      window.localStorage.setItem('windeck_glass_tint', glassTint);
      window.localStorage.setItem('windeck_backdrop', windowBackdrop);
    } catch {
      // Ignore storage failures
    }
  }

  async init() {
    this.applyTheme(this.settings.theme, this.settings.glassTint, this.settings.windowBackdrop);
    if (!this.inTauri) return;
    this.loading = true;
    try {
      // Lean startup: skip eager 80-row audit JSON & unused action catalog until needed.
      const [
        settings,
        overview,
        elevation,
        favorites,
        dashboardLayout,
        history,
        externalTools,
        pending,
        nativeBg,
        weatherIntro,
      ] = await Promise.all([
        api.getSettings(),
        api.getOverview(),
        api.getElevationStatus(),
        api.listFavorites(),
        api.getDashboardLayout().catch(() => createDefaultDashboardLayout()),
        api.listHistory(),
        api.listExternalTools(),
        api.takePendingOpenRoute(),
        api.getNativeBackdropActive().catch(() => false),
        api.takeWeatherIntro().catch(() => false),
      ]);
      this.settings = {
        ...DEFAULT_SETTINGS,
        ...settings,
        language: normalizeLanguage(settings.language),
      };
      this.advancedExpanded = this.settings.uiMode === 'expert';
      this.nativeBackdropActive = Boolean(nativeBg);
      this.applyTheme(
        this.settings.theme,
        this.settings.glassTint,
        this.settings.windowBackdrop,
      );
      void applyAppLanguage(this.settings.language);
      this.overview = overview;
      this.elevation = elevation;
      this.favorites = currentPages(favorites);
      this.dashboardLayout = this.normalizeLocalLayout(dashboardLayout);
      this.weatherIntro = weatherIntro && this.dashboardLayout.widgets.length === 0;
      this.history = currentPages(history);
      this.externalTools = externalTools;
      this.syncCountdownTimer();
      if (pending) {
        this.applyDeepLink(pending);
      }
      if (this.unlistenNav) {
        this.unlistenNav();
      }
      this.unlistenWeatherCity?.();
      this.unlistenWeatherCity = await listen<DashboardWidgetItem>('windeck://weather-city', ({ payload }) => {
        const card = this.dashboardLayout.widgets.find(w => w.kind === 'weather' && w.id === payload.id);
        if (card) card.target = payload.target;
      });
      this.unlistenNav = await listen<string>('windeck://navigate', (event) => {
        if (event.payload) {
          void api.takePendingOpenRoute();
          this.applyDeepLink(event.payload);
        }
      });
      if (this.unlistenMemCfg) {
        this.unlistenMemCfg();
      }
      this.unlistenMemCfg = await listen<MemoryGuardConfig>('windeck://mem-config', (event) => {
        if (event.payload && this.memTick) {
          this.memTick = {
            ...this.memTick,
            monitorEnabled: event.payload.monitorEnabled,
            autoReleaseEnabled: event.payload.autoReleaseEnabled,
            thresholdPercent: event.payload.thresholdPercent,
            showTopbarPill: event.payload.showTopbarPill,
            showTrayPercent: event.payload.showTrayPercent,
          };
        }
      });
      if (this.unlistenElevChanged) {
        this.unlistenElevChanged();
      }
      this.unlistenElevChanged = await listen<ElevationStatus>(
        'windeck://elevation-changed',
        (event) => {
          if (event.payload) {
            this.elevation = event.payload;
            this.syncCountdownTimer();
          }
        },
      );
      if (this.unlistenKeepAwake) {
        this.unlistenKeepAwake();
      }
      this.unlistenKeepAwake = await listen<KeepAwakeMode>(
        'windeck://keep-awake-changed',
        (event) => {
          if (event.payload && this.overview) {
            this.overview = { ...this.overview, keepAwakeMode: event.payload };
          }
          api.invalidateCache('overview', 'dashboard');
          void this.refreshOverview(true);
        },
      );
      if (this.unlistenSceneApplied) {
        this.unlistenSceneApplied();
      }
      this.unlistenSceneApplied = await listen<string>('windeck://scene-applied', () => {
        api.clearCache();
        void Promise.all([this.refreshOverview(true), this.refreshElevation()]);
      });
      if (this.unlistenMemTick) {
        this.unlistenMemTick();
      }
      this.unlistenMemTick = await listen<MemoryGuardTick>('windeck://mem-tick', (event) => {
        const tick = event.payload;
        if (!tick) return;
        this.memTick = tick;
        if (tick.newEvent && tick.newEvent.id !== this.lastMemEventId) {
          this.lastMemEventId = tick.newEvent.id;
          if (tick.newEvent.actualMode === 'skipped') {
            this.pushToast('warn', `内存自动守护：${tick.newEvent.note}`);
          } else {
            const freedMb = Math.round(tick.newEvent.freedBytes / (1024 * 1024));
            this.pushToast(
              'ok',
              `内存自动释放：${tick.newEvent.triggerLoadPercent}% → ${tick.newEvent.afterLoadPercent}%（回落约 ${freedMb} MB）`,
            );
          }
        }
      });
      void api
        .getMemoryGuardStatus()
        .then((st) => {
          if (st.config.monitorEnabled) {
            this.memTick = {
              running: st.running,
              monitorEnabled: st.config.monitorEnabled,
              autoReleaseEnabled: st.config.autoReleaseEnabled,
              thresholdPercent: st.config.thresholdPercent,
              showTopbarPill: st.config.showTopbarPill,
              showTrayPercent: st.config.showTrayPercent,
              canSilentDeepRelease: st.canSilentDeepRelease,
              isSelfElevated: st.isSelfElevated,
              current: st.current,
              aboveThresholdSecs: st.aboveThresholdSecs,
              cooldownRemainingSecs: st.cooldownRemainingSecs,
              totalAutoReleases: st.totalAutoReleases,
              totalFreedBytes: st.totalFreedBytes,
              newEvent: null,
            };
          }
        })
        .catch(() => {});
      if (this.unlistenIpTick) {
        this.unlistenIpTick();
      }
      this.unlistenIpTick = await listen<IpGuardTick>('windeck://ip-tick', (event) => {
        const tick = event.payload;
        if (!tick) return;
        this.ipTick = tick;
        if (this.ipNotifyToast && tick.newEvents && tick.newEvents.length > 0) {
          for (const ev of tick.newEvents) {
            if (!ev.oldIp || ev.id === this.lastIpEventId) continue;
            this.lastIpEventId = ev.id;
            const kind =
              ev.kind === 'cn'
                ? '国内直连 IP'
                : ev.kind === 'public'
                  ? '海外/代理 IP'
                  : '局域网 IP';
            const loc = ev.newLocation ? `（${ev.newLocation}）` : '';
            this.pushToast(
              ev.expectedMismatch ? 'error' : 'warn',
              `${kind}已变更：${ev.oldIp} → ${ev.newIp}${loc}`,
            );
          }
        }
      });
      if (this.unlistenIpCfg) {
        this.unlistenIpCfg();
      }
      this.unlistenIpCfg = await listen<IpGuardConfig>('windeck://ip-config', (event) => {
        if (event.payload) this.ipNotifyToast = event.payload.notifyToast;
      });
      void api
        .getIpGuardStatus()
        .then((st) => {
          this.ipNotifyToast = st.config.notifyToast;
          this.ipTick = {
            running: st.running,
            nextCheckInSecs: st.nextCheckInSecs,
            snapshot: st.snapshot,
            totalChanges: st.totalChanges,
            newEvents: [],
          };
        })
        .catch(() => {});
      if (this.unlistenCpuTick) {
        this.unlistenCpuTick();
      }
      this.unlistenCpuTick = await listen<CpuGuardTick>('windeck://cpu-tick', (event) => {
        if (event.payload) this.cpuTick = event.payload;
      });
      if (this.unlistenCpuCfg) {
        this.unlistenCpuCfg();
      }
      this.unlistenCpuCfg = await listen<CpuGuardConfig>('windeck://cpu-config', (event) => {
        if (event.payload) this.cpuCfg = event.payload;
      });
      if (this.unlistenCursorTick) {
        this.unlistenCursorTick();
      }
      this.unlistenCursorTick = await listen<CursorGuardTick>('windeck://cursor-tick', (event) => {
        if (event.payload) this.cursorTick = event.payload;
        const ev = event.payload?.newEvent;
        if (ev && ev.id !== this.lastCursorEventId) {
          this.lastCursorEventId = ev.id;
          if (ev.kind === 'hotkey_unlocked' || ev.kind === 'tray_unlocked' || ev.kind === 'auto_unlocked') {
            this.pushToast(ev.unlocked ? 'ok' : 'warn', ev.summary);
          } else if (ev.kind === 'detected') {
            this.pushToast('warn', ev.summary);
          }
        }
      });
      if (this.unlistenBtTick) {
        this.unlistenBtTick();
      }
      this.unlistenBtTick = await listen<BluetoothGuardTick>('windeck://bt-tick', (event) => {
        if (event.payload) this.btTick = event.payload;
        const list = event.payload?.newEvents ?? [];
        const newest = list[0];
        if (newest && newest.id !== this.lastBtEventId) {
          this.lastBtEventId = newest.id;
          this.pushToast('warn', newest.summary);
        }
      });
      if (this.unlistenProxyTrafficTick) {
        this.unlistenProxyTrafficTick();
      }
      this.unlistenProxyTrafficTick = await listen<ProxyTrafficTick>(
        'windeck://proxy-traffic-tick',
        (event) => {
          const tick = event.payload;
          if (!tick) return;
          this.proxyTrafficTick = tick;
          if (tick.quotaAlert && tick.quotaAlert !== this.lastProxyQuotaAlert) {
            this.lastProxyQuotaAlert = tick.quotaAlert;
            this.pushToast('warn', tick.quotaAlert);
          }
        },
      );
      if (this.unlistenProxyTrafficCfg) {
        this.unlistenProxyTrafficCfg();
      }
      this.unlistenProxyTrafficCfg = await listen<ProxyTrafficConfig>(
        'windeck://proxy-traffic-config',
        (event) => {
          if (event.payload) this.proxyTrafficCfg = event.payload;
        },
      );
      void api
        .getCpuGuardStatus()
        .then((st) => {
          this.cpuCfg = st.config;
          if (st.running || st.samples.length > 0) {
            this.cpuTick = {
              running: st.running,
              engaged: st.engaged,
              aboveSustainSecs: st.aboveSustainSecs,
              activeThrottledPids: st.activeThrottledPids,
              skippedElevatedPids: st.skippedElevatedPids,
              activeGroups: st.activeGroups,
              totalInterventions: st.totalInterventions,
              current: st.current,
              newEvent: null,
            };
          }
        })
        .catch(() => {});
      await this.readQuiet();
      if (this.quiet?.available && !this.unlistenQuiet) {
        this.unlistenQuiet = await listen('windeck://quietshift-phase', () => {
          void this.readQuiet().catch(() => {});
        });
        // Cover a state transition that raced the listener registration.
        await this.readQuiet();
      }
      if (this.unlistenUpdateState) {
        this.unlistenUpdateState();
      }
      this.unlistenUpdateState = await listen<UpdateOverviewStatus>(
        'windeck://update-state',
        (event) => {
          if (event.payload) this.applyUpdateOverview(event.payload);
        },
      );
      if (this.quiet?.managed) return;
      void api
        .getUpdateOverview()
        .then((ov) => this.applyUpdateOverview(ov))
        .catch(() => {});
      if (settings.autoCheckUpdates && !this.autoUpdateCheckedOnce && !(this.quiet?.available && this.quiet.choice === null)) {
        this.autoUpdateCheckedOnce = true;
        if (this.autoUpdateTimer) clearTimeout(this.autoUpdateTimer);
        this.autoUpdateTimer = setTimeout(() => {
          this.autoUpdateTimer = null;
          void this.runSilentUpdateCheck();
        }, 3000);
      }
    } catch (err) {
      this.pushToast('error', `初始化失败：${formatApiError(err)}`);
    } finally {
      this.loading = false;
    }
  }

  private syncCountdownTimer() {
    if (this.countdownTimer) {
      clearInterval(this.countdownTimer);
      this.countdownTimer = null;
    }
    if (this.elevation.active && !this.elevation.isSelfElevated) {
      this.countdownTimer = setInterval(() => {
        if (this.elevation.remainingSecs <= 1) {
          void this.refreshElevation();
        } else {
          this.elevation = {
            ...this.elevation,
            remainingSecs: this.elevation.remainingSecs - 1,
          };
        }
      }, 1000);
    }
  }

  dismissToast(id: number) {
    this.toasts = this.toasts.filter((t) => t.id !== id);
  }

  applyUpdateOverview(ov: UpdateOverviewStatus) {
    if (this.quiet?.managed) return;
    this.updateStatus = ov;
    if (ov.latest) {
      this.lastUpdateCheck = ov.latest;
    }
  }

  private async runSilentUpdateCheck() {
    if (!this.inTauri || this.quiet?.managed || !this.settings.autoCheckUpdates) return;
    try {
      const ov = await api.triggerAutoUpdateCheck();
      this.applyUpdateOverview(ov);
    } catch {
      // Quietly ignore transient network/offline failures during cooldown-gated check.
    }
  }

  async refreshUpdateOverview() {
    if (this.quiet?.managed) return;
    if (!this.inTauri) return;
    try {
      const ov = await api.getUpdateOverview();
      this.applyUpdateOverview(ov);
    } catch {
      // ignore
    }
  }

  async dismissUpdateBanner() {
    const tag = this.updateStatus?.latest?.latestTag;
    if (!this.inTauri || !tag) return;
    try {
      const ov = await api.dismissUpdateBanner(tag);
      this.applyUpdateOverview(ov);
    } catch (err) {
      this.pushToast('warn', formatApiError(err));
    }
  }

  async snoozeUpdateReminder(days = 3) {
    const tag = this.updateStatus?.latest?.latestTag;
    if (!this.inTauri || !tag) return;
    try {
      const ov = await api.snoozeUpdateReminder(tag, days);
      this.applyUpdateOverview(ov);
      if (days > 0) {
        this.pushToast('info', `${days} 天内不再主动提示，可随时点击顶栏徽章更新`);
      }
    } catch (err) {
      this.pushToast('warn', formatApiError(err));
    }
  }

  async clearUpdateSnooze() {
    if (!this.inTauri) return;
    try {
      const ov = await api.snoozeUpdateReminder(
        this.updateStatus?.latest?.latestTag ?? 'clear',
        0,
      );
      this.applyUpdateOverview(ov);
    } catch (err) {
      this.pushToast('warn', formatApiError(err));
    }
  }

  async skipUpdateVersion(tag: string | null) {
    if (!this.inTauri) return;
    try {
      const ov = await api.skipUpdateVersion(tag);
      this.applyUpdateOverview(ov);
      if (tag) {
        this.pushToast('info', `已跳过 ${tag}，有更新版本发布时将再次提醒`);
      } else {
        this.pushToast('ok', '已恢复更新提醒');
      }
    } catch (err) {
      this.pushToast('warn', formatApiError(err));
    }
  }

  async applyReadyUpdateNow(switchToStandard = false) {
    if (!this.inTauri || this.updateApplyBusy) return;
    this.updateApplyBusy = true;
    try {
      const msg = await api.applyDownloadedUpdate(switchToStandard);
      this.pushToast('ok', msg);
    } catch (err) {
      await this.refreshUpdateOverview();
      this.updateApplyBusy = false;
      const dl = this.updateStatus?.download;
      if (dl?.phase === 'ready' && !dl.canApply && dl.access !== 'switchToStandard') {
        if (this.activeRoute !== 'settings') this.navigate('settings', 'update');
        return;
      }
      this.pushToast('error', formatApiError(err));
    }
  }

  async refreshOverview(force = false) {
    if (!this.inTauri) return;
    try {
      this.overview = await api.getOverview(force);
    } catch (err) {
      this.pushToast('error', `刷新状态失败：${formatApiError(err)}`);
    }
  }

  async refreshElevation() {
    if (!this.inTauri) return;
    try {
      this.elevation = await api.getElevationStatus();
      this.syncCountdownTimer();
    } catch {
      // ignore transient errors
    }
  }

  async refreshAudits(moduleFilter?: string, query?: string) {
    if (!this.inTauri) return;
    if (arguments.length > 0) {
      this.lastAuditModuleFilter = moduleFilter;
      this.lastAuditQuery = query;
    }
    const seq = ++this.auditFetchSeq;
    try {
      const rows = await api.listAudits({
        limit: 120,
        moduleFilter: this.lastAuditModuleFilter,
        query: this.lastAuditQuery,
      });
      if (seq === this.auditFetchSeq) {
        this.audits = rows;
      }
    } catch (err) {
      if (seq === this.auditFetchSeq) {
        this.pushToast('error', `加载审计日志失败：${formatApiError(err)}`);
      }
    }
  }

  // Interval changes are persisted first. Failed writes must not show a
  // different setting or start an unapproved fallback check.
  async saveCheckInterval(seconds: number) {
    const next = {
      ...this.settings,
      autoCheckUpdates: seconds !== 0,
      updateCheckIntervalSeconds: seconds || this.settings.updateCheckIntervalSeconds,
    };
    const saved = this.inTauri ? await api.saveSettings(next) : next;
    this.settings.autoCheckUpdates = saved.autoCheckUpdates;
    this.settings.updateCheckIntervalSeconds = saved.updateCheckIntervalSeconds;
    if (!this.inTauri) return;
    await this.readQuiet();
    if (this.autoUpdateTimer) {
      clearTimeout(this.autoUpdateTimer);
      this.autoUpdateTimer = null;
    }
    // The regular updater checks only on window open and explicit changes.
    if (seconds && !this.quiet?.managed && !(this.quiet?.available && this.quiet.choice === null)) {
      void this.runSilentUpdateCheck();
    }
  }

  async saveSettings(next: AppSettings, silent = false) {
    const normalized: AppSettings = {
      ...DEFAULT_SETTINGS,
      ...next,
      language: normalizeLanguage(next.language),
    };
    this.settings = normalized;
    this.applyTheme(normalized.theme, normalized.glassTint, normalized.windowBackdrop);
    void applyAppLanguage(normalized.language);
    if (!this.inTauri) return;
    try {
      const saved = await api.saveSettings(normalized);
      await this.readQuiet();
      const nativeBg = await api.getNativeBackdropActive().catch(() => this.nativeBackdropActive);
      this.settings = {
        ...DEFAULT_SETTINGS,
        ...saved,
        language: normalizeLanguage(saved.language),
      };
      this.nativeBackdropActive = Boolean(nativeBg);
      this.applyTheme(
        this.settings.theme,
        this.settings.glassTint,
        this.settings.windowBackdrop,
      );
      void applyAppLanguage(this.settings.language);
      await this.refreshElevation();
      if (!silent) this.pushToast('ok', '设置已保存');
    } catch (err) {
      this.pushToast('error', `保存设置失败：${formatApiError(err)}`);
    }
  }

  async setLanguage(language: AppLanguage) {
    const normalized = normalizeLanguage(language);
    if (this.settings.language === normalized) return;
    await this.saveSettings({ ...this.settings, language: normalized }, true);
    this.pushToast(
      'ok',
      normalized === 'en-US' ? 'Language switched to English' : '界面语言已切换为简体中文',
    );
  }

  async setGlassTint(glassTint: GlassTint) {
    if (this.settings.glassTint === glassTint) return;
    const labels: Record<GlassTint, string> = {
      dusk: '深空暮蓝',
      titanium: '烟熏钛金',
      warm: '暖夜曜石',
    };
    await this.saveSettings({ ...this.settings, glassTint }, true);
    this.pushToast('info', `暗玻璃底光已切换为：${labels[glassTint]}`);
  }

  async setWindowBackdrop(windowBackdrop: WindowBackdrop) {
    if (this.settings.windowBackdrop === windowBackdrop) return;
    const labels: Record<WindowBackdrop, string> = {
      acrylic: 'Win11 原生 Acrylic 液态玻璃',
      mica: 'Win11 原生 Mica 云母',
      solid: '纯色氛围渐变（不透底）',
    };
    await this.saveSettings({ ...this.settings, windowBackdrop }, true);
    this.pushToast('info', `窗口透底已切换为：${labels[windowBackdrop]}`);
  }

  async setUiMode(mode: UiMode) {
    if (this.settings.uiMode === mode) return;
    await this.saveSettings({ ...this.settings, uiMode: mode }, true);
    if (mode === 'expert') {
      this.advancedExpanded = true;
    } else if (!this.currentLocation.advanced) {
      this.advancedExpanded = false;
    }
    this.pushToast('info', mode === 'simple' ? '已切换为「简单模式」（只看大白话与常用开关）' : '已切换为「专业模式」（显示完整路径与高级参数）');
  }

  async cycleTheme() {
    const order: AppSettings['theme'][] = ['system', 'light', 'dark'];
    const next = order[(order.indexOf(this.settings.theme) + 1) % order.length];
    const labels: Record<AppSettings['theme'], string> = {
      system: '跟随系统',
      light: '浅色液态玻璃',
      dark: '暗色液态玻璃',
    };
    await this.saveSettings({ ...this.settings, theme: next }, true);
    this.pushToast('info', `外观已切换为：${labels[next]}`);
  }

  async setKeepAwake(mode: KeepAwakeMode) {
    if (!this.inTauri) {
      this.pushToast('warn', '请在 Tauri 桌面端中执行系统操作');
      return;
    }
    this.busyLabel = '正在更新防休眠状态…';
    try {
      const res = await api.executeAction('power.keep_awake.set', { mode });
      await Promise.all([this.refreshOverview(true), this.refreshAudits()]);
      this.pushToast(res.status === 'noop' ? 'info' : 'ok', res.message);
    } catch (err) {
      await this.refreshAudits();
      this.pushToast('error', formatApiError(err));
    } finally {
      this.busyLabel = null;
    }
  }

  async runSandboxNote(note: string) {
    if (!this.inTauri) return;
    this.busyLabel = '正在写入沙盒快照…';
    try {
      const res = await api.executeAction('audit.sandbox_note.set', { note });
      await Promise.all([this.refreshOverview(true), this.refreshAudits()]);
      this.pushToast(res.status === 'noop' ? 'info' : 'ok', `沙盒演练：${res.message}`);
    } catch (err) {
      await this.refreshAudits();
      this.pushToast('error', formatApiError(err));
    } finally {
      this.busyLabel = null;
    }
  }

  async pingElevation() {
    if (!this.inTauri) {
      this.pushToast('warn', '请在 Tauri 桌面端中测试 UAC 提权通道');
      return;
    }
    this.busyLabel = '等待 UAC 授权 / 提权通道握手…';
    try {
      const res = await api.executeAction('system.elevation.ping', {});
      await Promise.all([this.refreshElevation(), this.refreshAudits(), this.refreshOverview()]);
      this.pushToast('ok', res.message);
    } catch (err) {
      await Promise.all([this.refreshElevation(), this.refreshAudits()]);
      this.pushToast('warn', formatApiError(err));
    } finally {
      this.busyLabel = null;
    }
  }

  async unlockElevation() {
    if (!this.inTauri) return;
    this.busyLabel = '等待 UAC 授权…';
    try {
      this.elevation = await api.unlockElevation();
      this.syncCountdownTimer();
      this.pushToast('ok', `管理员授权窗已开启（PID ${this.elevation.workerPid ?? '-'}）`);
    } catch (err) {
      this.pushToast('warn', formatApiError(err));
    } finally {
      this.busyLabel = null;
    }
  }

  async lockElevation() {
    if (!this.inTauri) return;
    try {
      this.elevation = await api.lockElevation();
      this.syncCountdownTimer();
      this.pushToast('info', '已锁定并退出提权 Worker');
    } catch (err) {
      this.pushToast('error', formatApiError(err));
    }
  }

  async rollback(auditId: string, moduleFilter?: string, query?: string) {
    if (!this.inTauri) return;
    if (moduleFilter !== undefined || query !== undefined) {
      this.lastAuditModuleFilter = moduleFilter;
      this.lastAuditQuery = query;
    }
    this.busyLabel = '正在从快照回滚…';
    try {
      const res = await api.rollbackAudit(auditId);
      await Promise.all([
        this.refreshOverview(true),
        this.refreshElevation(),
        this.refreshAudits(),
      ]);
      this.pushToast('ok', res.message);
      return true;
    } catch (err) {
      await Promise.all([this.refreshElevation(), this.refreshAudits()]);
      this.pushToast('error', `回滚失败：${formatApiError(err)}`);
    } finally {
      this.busyLabel = null;
    }
  }

  async openNativeTool(tool: NativeToolId, label?: string) {
    if (!this.inTauri) {
      this.pushToast('warn', '仅支持在桌面端启动 Windows 原生工具');
      return;
    }
    try {
      await api.openNativeTool(tool);
      if (label) this.pushToast('info', `已启动：${label}`);
    } catch (err) {
      this.pushToast('error', formatApiError(err));
    }
  }

  async unlockCursorNow() {
    if (!this.inTauri) {
      this.pushToast('warn', '仅支持在桌面端解除鼠标锁定');
      return;
    }
    try {
      const res = await api.unlockCursorNow();
      this.pushToast(res.stillClipped ? 'warn' : res.wasClipped ? 'ok' : 'info', res.message);
    } catch (err) {
      this.pushToast('error', formatApiError(err));
    }
  }

  async minimizeToTrayOnly() {
    if (!this.inTauri) return;
    await api.minimizeToTrayOnly();
  }

  async quitApp() {
    if (!this.inTauri) return;
    await api.quitApp();
  }

  destroy() {
    this.unlistenQuiet?.();
    this.unlistenQuiet = null;
    this.quietRead++;
    if (this.btHotplugTimer) {
      clearTimeout(this.btHotplugTimer);
      this.btHotplugTimer = null;
    }
    if (this.countdownTimer) {
      clearInterval(this.countdownTimer);
      this.countdownTimer = null;
    }
    this.unlistenWeatherCity?.();
    this.unlistenWeatherCity = null;
    if (this.unlistenNav) {
      this.unlistenNav();
      this.unlistenNav = null;
    }
    if (this.unlistenMemTick) {
      this.unlistenMemTick();
      this.unlistenMemTick = null;
    }
    if (this.unlistenMemCfg) {
      this.unlistenMemCfg();
      this.unlistenMemCfg = null;
    }
    if (this.unlistenElevChanged) {
      this.unlistenElevChanged();
      this.unlistenElevChanged = null;
    }
    if (this.unlistenKeepAwake) {
      this.unlistenKeepAwake();
      this.unlistenKeepAwake = null;
    }
    if (this.unlistenSceneApplied) {
      this.unlistenSceneApplied();
      this.unlistenSceneApplied = null;
    }
    if (this.unlistenCpuTick) {
      this.unlistenCpuTick();
      this.unlistenCpuTick = null;
    }
    if (this.unlistenCpuCfg) {
      this.unlistenCpuCfg();
      this.unlistenCpuCfg = null;
    }
    if (this.unlistenCursorTick) {
      this.unlistenCursorTick();
      this.unlistenCursorTick = null;
    }
    if (this.unlistenBtTick) {
      this.unlistenBtTick();
      this.unlistenBtTick = null;
    }
    if (this.unlistenIpTick) {
      this.unlistenIpTick();
      this.unlistenIpTick = null;
    }
    if (this.unlistenIpCfg) {
      this.unlistenIpCfg();
      this.unlistenIpCfg = null;
    }
    if (this.unlistenProxyTrafficTick) {
      this.unlistenProxyTrafficTick();
      this.unlistenProxyTrafficTick = null;
    }
    if (this.unlistenProxyTrafficCfg) {
      this.unlistenProxyTrafficCfg();
      this.unlistenProxyTrafficCfg = null;
    }
    if (this.unlistenUpdateState) {
      this.unlistenUpdateState();
      this.unlistenUpdateState = null;
    }
    if (this.autoUpdateTimer) {
      clearTimeout(this.autoUpdateTimer);
      this.autoUpdateTimer = null;
    }
    destroyI18n();
  }
}

export const appStore = new AppStore();
