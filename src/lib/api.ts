import { Channel, invoke } from '@tauri-apps/api/core';
import type { HmclEnvironment } from './hmcl-environment';
import {
  cachedInvoke,
  clearAllCache,
  invalidateCachePrefix,
  invalidateForAction,
} from './cache';
import type {
  ActionPreview,
  ActionResult,
  ActionSpec,
  ActiveNetRouteInfo,
  ApiErrorPayload,
  AppCacheItem,
  AppSettings,
  AuditEntry,
  BluetoothGuardConfig,
  BluetoothGuardStatus,
  CargoJobsStatus,
  ClipboardActionResult,
  CodexReport,
  ColorSampleResult,
  ContextMenuItem,
  CpuGuardConfig,
  CpuGuardStatus,
  CommitConfig,
  CommitSnapshot,
  CommitStatus,
  CommitUsage,
  CrashLogSnapshot,
  CursorBinarySuspect,
  CursorGuardConfig,
  CursorGuardStatus,
  CursorSnapshot,
  CursorUnlockResult,
  CursorWindowMatch,
  DashboardExtra,
  DashboardLayoutConfig,
  DashboardWidgetItem,
  DefaultBrowserSnapshot,
  DefenderInfo,
  DisallowedCertInfo,
  DiskHealthSnapshot,
  DisplayAudioSnapshot,
  DnsBenchResult,
  DriverStoreSnapshot,
  EcoQosSnapshot,
  ElevationStatus,
  EnvVarEntry,
  ExeMetaPreview,
  ExternalToolEntry,
  FavoriteItem,
  FeaturesRuntimesSnapshot,
  FileCertPreview,
  FileDefenderScanResult,
  FileInspectReport,
  FileLockReport,
  FloatBallConfig,
  FloatBallStatus,
  HardwareSpecSheet,
  HealthCheckReport,
  HealthCheckStatus,
  HistoryItem,
  InspectorConfigSaveInput,
  InspectorConfigStatus,
  InspectorHistoryItem,
  InspectorKeyTestResult,
  InputMethodLiveState,
  InputMethodSnapshot,
  DesktopCacheGroup,
  InstalledAppItem,
  IpGuardConfig,
  IpGuardStatus,
  LinkInspectReport,
  MemoryGuardConfig,
  MemoryGuardStatus,
  MemorySnapshot,
  NativeToolId,
  NetworkSnapshot,
  NtpProbeResult,
  PingProbeResult,
  PowerStateSnapshot,
  ProxyControllerTestResult,
  ProxyTrafficConfig,
  ProxyTrafficRange,
  ProxyTrafficReport,
  ProxyTrafficStatus,
  PublicIpInfo,
  ScheduleStateSnapshot,
  SecuritySnapshot,
  ServicesSnapshot,
  SpaceAnalysisResult,
  SpaceProgress,
  DiskUsageInfo,
  SpeedTestNode,
  SpeedTestResult,
  StartupInventory,
  StutterDiagnosisSnapshot,
  SystemFontEntry,
  SystemOverview,
  TimeSyncSnapshot,
  TracerouteResult,
  TrafficSample,
  TweaksSnapshot,
  UpdateCheckResult,
  UpdateDownloadStatus,
  UpdateOverviewStatus,
  UwpAppItem,
  WifiProfileSecret,
  WindowManagerSnapshot,
  WingetExportPreview,
  WingetSearchItem,
  WingetUpgradeItem,
} from './types';

export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

export function formatApiError(err: unknown): string {
  if (typeof err === 'string') return err;
  if (err && typeof err === 'object') {
    const e = err as Partial<ApiErrorPayload> & { message?: string };
    if (e.message) return e.message;
  }
  return '发生未知错误';
}

const TTL_SHORT = 15_000;
const TTL_MED = 45_000;
const TTL_LONG = 180_000;

export interface HmclProgress {
  version: string;
  bytes: number;
  total: number | null;
}

export interface HmclFile {
  path: string;
  bytes: number;
  sha256: string;
}

export const api = {
  clearCache: () => clearAllCache(),
  invalidateCache: (...prefixes: string[]) => invalidateCachePrefix(...prefixes),

  getOverview: (force = false) =>
    cachedInvoke('overview', 8_000, () => invoke<SystemOverview>('get_overview'), force),
  getDashboardExtra: (force = false) =>
    cachedInvoke(
      'dashboard',
      TTL_SHORT,
      () => invoke<DashboardExtra>('get_dashboard_extra'),
      force,
    ),
  takePendingOpenRoute: () => invoke<string | null>('take_pending_open_route'),
  listActions: (force = false) =>
    cachedInvoke('actions', TTL_LONG, () => invoke<ActionSpec[]>('list_actions'), force),
  previewAction: (actionId: string, input: Record<string, unknown>) =>
    invoke<ActionPreview>('preview_action', { actionId, input }),
  executeAction: async (actionId: string, input: Record<string, unknown>) => {
    try {
      return await invoke<ActionResult>('execute_action', { actionId, input });
    } finally {
      invalidateForAction(actionId);
    }
  },
  rollbackAudit: async (auditId: string) => {
    try {
      return await invoke<ActionResult>('rollback_audit', { auditId });
    } finally {
      clearAllCache();
    }
  },
  listAudits: (params?: { limit?: number; moduleFilter?: string; query?: string }) =>
    invoke<AuditEntry[]>('list_audits', {
      limit: params?.limit ?? 100,
      moduleFilter: params?.moduleFilter ?? null,
      query: params?.query ?? null,
    }),
  getSettings: () => invoke<AppSettings>('get_settings'),
  saveSettings: (settings: AppSettings) => invoke<AppSettings>('save_settings', { settings }),
  getNativeBackdropActive: () => invoke<boolean>('get_native_backdrop_active'),
  getElevationStatus: () => invoke<ElevationStatus>('get_elevation_status'),
  unlockElevation: () => invoke<ElevationStatus>('unlock_elevation'),
  lockElevation: () => invoke<ElevationStatus>('lock_elevation'),
  openNativeTool: (tool: NativeToolId) => invoke<void>('open_native_tool', { tool }),
  revealInExplorer: (path: string) => invoke<void>('reveal_in_explorer', { path }),
  getStartupInventory: (includeSystemTasks = false, force = false) =>
    cachedInvoke(
      `startup:${includeSystemTasks ? '1' : '0'}`,
      TTL_MED,
      () => invoke<StartupInventory>('get_startup_inventory', { includeSystemTasks }),
      force,
    ),
  getPowerState: (force = false) =>
    cachedInvoke('power:state', TTL_MED, () => invoke<PowerStateSnapshot>('get_power_state'), force),
  queryPowerRequestsElevated: () => invoke<string>('query_power_requests_elevated'),
  getEcoqosSnapshot: (force = false) =>
    cachedInvoke(
      'ecoqos:state',
      TTL_SHORT,
      () => invoke<EcoQosSnapshot>('get_ecoqos_snapshot'),
      force,
    ),
  getScheduleState: (force = false) =>
    cachedInvoke(
      'schedule:state',
      TTL_MED,
      () => invoke<ScheduleStateSnapshot>('get_schedule_state'),
      force,
    ),
  getTimesyncSnapshot: (force = false) =>
    cachedInvoke(
      'timesync:state',
      TTL_MED,
      () => invoke<TimeSyncSnapshot>('get_timesync_snapshot'),
      force,
    ),
  probeNtpServers: (extraHost?: string) =>
    invoke<NtpProbeResult[]>('probe_ntp_servers', { extraHost: extraHost || null }),
  listWifiPasswords: () => invoke<WifiProfileSecret[]>('list_wifi_passwords'),
  benchmarkDns: () => invoke<DnsBenchResult[]>('benchmark_dns'),
  queryPublicIp: () => invoke<PublicIpInfo>('query_public_ip'),
  sampleNetworkTraffic: (includeConnections = false) =>
    invoke<TrafficSample>('sample_network_traffic', { includeConnections }),
  getServicesSnapshot: (includeMicrosoft = false, includeMsTasks = false, force = false) =>
    cachedInvoke(
      `services:${includeMicrosoft ? '1' : '0'}:${includeMsTasks ? '1' : '0'}`,
      TTL_MED,
      () =>
        invoke<ServicesSnapshot>('get_services_snapshot', { includeMicrosoft, includeMsTasks }),
      force,
    ),
  getNetworkSnapshot: (includePorts = true, force = false) =>
    cachedInvoke(
      `network:${includePorts ? '1' : '0'}`,
      TTL_MED,
      () => invoke<NetworkSnapshot>('get_network_snapshot', { includePorts }),
      force,
    ),
  getDisplayAudioSnapshot: (force = false) =>
    cachedInvoke(
      'display:state',
      TTL_SHORT,
      () => invoke<DisplayAudioSnapshot>('get_display_audio_snapshot'),
      force,
    ),
  identifyMonitors: (targetKey?: string, durationMs = 3200) =>
    invoke<number>('identify_monitors', { targetKey: targetKey ?? null, durationMs }),
  confirmDisplayChange: () => invoke<boolean>('confirm_display_change'),
  revertDisplayChange: () => invoke<boolean>('revert_display_change'),
  getPendingDisplayChangeSecs: () => invoke<number | null>('get_pending_display_change_secs'),
  getInputMethodSnapshot: () => invoke<InputMethodSnapshot>('get_input_method_snapshot'),
  inputMethodLiveState: () => invoke<InputMethodLiveState>('input_method_live_state'),
  inputMethodKey: (action: 'capsOff' | 'toggleMode') => invoke<void>('input_method_key', { action }),
  switchInputMethod: (id: string) => invoke<void>('switch_input_method', { id }),
  startInputProcess: () => invoke<void>('start_input_process'),
  openWeTypeSettings: () => invoke<void>('open_wetype_settings'),
  getTweaksSnapshot: (force = false) =>
    cachedInvoke(
      'tweaks:state',
      TTL_MED,
      () => invoke<TweaksSnapshot>('get_tweaks_snapshot'),
      force,
    ),
  listAllEnvVars: (force = false) =>
    cachedInvoke('env:all', TTL_MED, () => invoke<EnvVarEntry[]>('list_all_env_vars'), force),
  listContextMenuItems: (force = false) =>
    cachedInvoke(
      'ctx_menu:all',
      TTL_MED,
      () => invoke<ContextMenuItem[]>('list_context_menu_items'),
      force,
    ),
  getSecuritySnapshot: (force = false) =>
    cachedInvoke(
      'security:state',
      TTL_MED,
      () => invoke<SecuritySnapshot>('get_security_snapshot'),
      force,
    ),
  queryDefenderElevated: () => invoke<DefenderInfo>('query_defender_elevated'),
  listDisallowedCerts: (force = false) =>
    cachedInvoke(
      'certs:disallowed',
      TTL_MED,
      () => invoke<DisallowedCertInfo[]>('list_disallowed_certs'),
      force,
    ),
  inspectFileCert: (path: string) => invoke<FileCertPreview>('inspect_file_cert', { path }),
  getDefaultBrowserSnapshot: () => invoke<DefaultBrowserSnapshot>('get_default_browser_snapshot'),
  openDefaultBrowserSettings: (browserId: string | null) =>
    invoke<void>('open_default_browser_settings', { browserId }),
  scanDesktopCaches: () => invoke<DesktopCacheGroup[]>('scan_desktop_caches'),
  listInstalledApps: (force = false) =>
    cachedInvoke(
      'software:installed',
      TTL_LONG,
      () => invoke<InstalledAppItem[]>('list_installed_apps'),
      force,
    ),
  listWingetUpgrades: (force = false) =>
    cachedInvoke(
      'winget:upgrades',
      TTL_LONG,
      () => invoke<WingetUpgradeItem[]>('list_winget_upgrades'),
      force,
    ),
  searchWingetPackages: (query: string) =>
    invoke<WingetSearchItem[]>('search_winget_packages', { query }),
  listDriverStore: (force = false) =>
    cachedInvoke(
      'drivers:store',
      TTL_LONG,
      () => invoke<DriverStoreSnapshot>('list_driver_store'),
      force,
    ),
  getFeaturesAndRuntimes: (force = false) =>
    cachedInvoke(
      'features:runtimes',
      TTL_LONG,
      () => invoke<FeaturesRuntimesSnapshot>('get_features_and_runtimes'),
      force,
    ),
  getDiskHealth: (force = false) =>
    cachedInvoke(
      'disk:health',
      TTL_LONG,
      () => invoke<DiskHealthSnapshot>('get_disk_health'),
      force,
    ),
  storageDrives: () => invoke<DiskUsageInfo[]>('storage_drives'),
  analyzeDiskSpace: (root: string, update: (value: SpaceProgress) => void) => {
    const onProgress = new Channel<SpaceProgress>();
    onProgress.onmessage = update;
    return invoke<SpaceAnalysisResult>('analyze_disk_space', { root, onProgress });
  },
  cancelDiskSpace: () => invoke<void>('cancel_disk_space'),
  scanAppCaches: (drive: string) => invoke<AppCacheItem[]>('scan_app_caches', { drive }),
  getMemorySnapshot: () => invoke<MemorySnapshot>('get_memory_snapshot'),
  findFileLocks: (path: string) => invoke<FileLockReport>('find_file_locks', { path }),
  listWindows: () => invoke<WindowManagerSnapshot>('list_windows'),
  downloadHmcl: (update: (progress: HmclProgress) => void) => {
    const onProgress = new Channel<HmclProgress>();
    onProgress.onmessage = update;
    return invoke<HmclFile>('download_hmcl', { onProgress });
  },
  cancelHmcl: () => invoke<void>('cancel_hmcl'),
  openHmclSite: (java = false) => invoke<void>('open_hmcl_site', { java }),
  inspectHmclEnvironment: () => invoke<HmclEnvironment>('inspect_hmcl_environment'),
  listExternalTools: () => invoke<ExternalToolEntry[]>('list_external_tools'),
  inspectExeMeta: (path: string) => invoke<ExeMetaPreview>('inspect_exe_meta', { path }),
  launchExternalTool: (id: string, forceAdmin?: boolean) =>
    invoke<string>('launch_external_tool', { id, forceAdmin: forceAdmin ?? null }),
  listFavorites: () => invoke<FavoriteItem[]>('list_favorites'),
  saveFavorites: (items: FavoriteItem[]) => invoke<FavoriteItem[]>('save_favorites', { items }),
  takeWeatherIntro: () => invoke<boolean>('take_weather_intro'),
  getDashboardLayout: () => invoke<DashboardLayoutConfig>('get_dashboard_layout'),
  locateWeatherCity: (source: 'ipip' | 'ipsb') =>
    invoke<import('./weather-location').CityHint | null>('locate_weather_city', { source }),
  weatherClockHour12: () => invoke<boolean | null>('weather_clock_hour12'),
  openWeatherWindow: (drag: boolean) => invoke<void>('open_weather_window', { drag }),
  setWeatherCity: (id: string, target: string) => invoke<DashboardWidgetItem>('set_weather_city', { id, target }),
  saveDashboardLayout: (layout: DashboardLayoutConfig) =>
    invoke<DashboardLayoutConfig>('save_dashboard_layout', { layout }),
  listHistory: () => invoke<HistoryItem[]>('list_history'),
  recordHistory: (route: string, tab: string | null, label: string) =>
    invoke<HistoryItem[]>('record_history', { route, tab, label }),
  exportConfigBundle: () => invoke<string>('export_config_bundle'),
  pickPathDialog: (params: {
    pickFolder: boolean;
    title: string;
    filterLabel?: string;
    filterSpec?: string;
  }) =>
    invoke<string | null>('pick_path_dialog', {
      pickFolder: params.pickFolder,
      title: params.title,
      filterLabel: params.filterLabel ?? null,
      filterSpec: params.filterSpec ?? null,
    }),
  createDesktopShortcut: (name: string, routeTarget: string, description: string) =>
    invoke<string>('create_desktop_shortcut', { name, routeTarget, description }),
  readCrashLogs: (days = 30, force = false) =>
    cachedInvoke(
      `crash:${days}`,
      TTL_LONG,
      () => invoke<CrashLogSnapshot>('read_crash_logs', { days, force }),
      force,
    ),
  getHardwareSpecs: (force = false) =>
    cachedInvoke(
      'specs:sheet',
      300_000,
      () => invoke<HardwareSpecSheet>('get_hardware_specs'),
      force,
    ),
  exportHardwareSpecsFile: (destDir: string, format: 'md' | 'txt') =>
    invoke<string>('export_hardware_specs_file', { destDir, format }),
  runHealthCheck: (includeWinget = false) =>
    invoke<HealthCheckReport>('run_health_check', { includeWinget }),
  startHealthCheck: (includeWinget = false) =>
    invoke<HealthCheckStatus>('start_health_check', { includeWinget }),
  getHealthCheckStatus: () => invoke<HealthCheckStatus>('get_health_check_status'),
  cancelHealthCheck: () => invoke<HealthCheckStatus>('cancel_health_check'),
  listUwpApps: (force = false) =>
    cachedInvoke('uwp:list', TTL_LONG, () => invoke<UwpAppItem[]>('list_uwp_apps'), force),
  inspectWingetExportFile: (path: string) =>
    invoke<WingetExportPreview>('inspect_winget_export_file', { path }),
  listSpeedtestNodes: (force = false) =>
    cachedInvoke(
      'speedtest:nodes',
      600_000,
      () => invoke<SpeedTestNode[]>('list_speedtest_nodes'),
      force,
    ),
  getActiveNetRoute: (force = false) =>
    cachedInvoke(
      'net_route',
      TTL_SHORT,
      () => invoke<ActiveNetRouteInfo>('get_active_net_route'),
      force,
    ),
  runSpeedTest: (nodeId: string, durationSecs = 6, includeUpload = false) =>
    invoke<SpeedTestResult>('run_speed_test', { nodeId, durationSecs, includeUpload }),
  listSpeedtestHistory: () => invoke<SpeedTestResult[]>('list_speedtest_history'),
  clearSpeedtestHistory: () => invoke<void>('clear_speedtest_history'),
  checkAppUpdate: () => invoke<UpdateCheckResult>('check_app_update'),
  getUpdateOverview: () => invoke<UpdateOverviewStatus>('get_update_overview'),
  triggerAutoUpdateCheck: () => invoke<UpdateOverviewStatus>('trigger_auto_update_check'),
  dismissUpdateBanner: (tag: string) =>
    invoke<UpdateOverviewStatus>('dismiss_update_banner', { tag }),
  snoozeUpdateReminder: (tag: string, days: number) =>
    invoke<UpdateOverviewStatus>('snooze_update_reminder', { tag, days }),
  skipUpdateVersion: (tag: string | null) =>
    invoke<UpdateOverviewStatus>('skip_update_version', { tag }),
  openReleaseUrl: (url: string) => invoke<void>('open_release_url', { url }),
  startUpdateDownload: (params: {
    tag: string;
    assetName: string;
    downloadUrl: string;
    checksumUrl?: string | null;
    expectedSize?: number | null;
  }) =>
    invoke<UpdateDownloadStatus>('start_update_download', {
      tag: params.tag,
      assetName: params.assetName,
      downloadUrl: params.downloadUrl,
      checksumUrl: params.checksumUrl ?? null,
      expectedSize: params.expectedSize ?? null,
    }),
  getUpdateDownloadStatus: () =>
    invoke<UpdateDownloadStatus>('get_update_download_status'),
  cancelUpdateDownload: () =>
    invoke<UpdateDownloadStatus>('cancel_update_download'),
  applyDownloadedUpdate: (switchToStandard: boolean) =>
    invoke<string>('apply_downloaded_update', { switchToStandard }),
  revealDownloadedUpdate: () => invoke<void>('reveal_downloaded_update'),
  getCommitGuardStatus: () => invoke<CommitStatus>('get_commit_guard_status'),
  saveCommitGuardConfig: (config: CommitConfig) =>
    invoke<CommitStatus>('save_commit_guard_config', { config }),
  inspectCommitNow: () => invoke<[CommitSnapshot, CommitUsage[]]>('inspect_commit_now'),
  getCommitMembers: (name: string) => invoke<CommitUsage[]>('get_commit_members', { name }),
  getCommitHistory: (before: number | null, eventsOnly: boolean) =>
    invoke<CommitSnapshot[]>('get_commit_history', { before, eventsOnly }),
  exportCommitHistory: (eventsOnly: boolean) => invoke<string>('export_commit_history', { eventsOnly }),
  clearCommitHistory: () => invoke<void>('clear_commit_history'),

  getMemoryGuardStatus: () => invoke<MemoryGuardStatus>('get_memory_guard_status'),
  saveMemoryGuardConfig: (config: MemoryGuardConfig) =>
    invoke<MemoryGuardStatus>('save_memory_guard_config', { config }),
  clearMemoryGuardEvents: () => invoke<void>('clear_memory_guard_events'),
  syncGlassTints: (start: string, tints: number[]) => invoke<void>('sync_glass_tints', { start, tints }),
  getFloatBallStatus: () => invoke<FloatBallStatus>('get_float_ball_status'),
  saveFloatBallConfig: (config: FloatBallConfig) =>
    invoke<FloatBallStatus>('save_float_ball_config', { config }),
  resetFloatBallPosition: () => invoke<FloatBallStatus>('reset_float_ball_position'),
  getIpGuardStatus: () => invoke<IpGuardStatus>('get_ip_guard_status'),
  saveIpGuardConfig: (config: IpGuardConfig) =>
    invoke<IpGuardStatus>('save_ip_guard_config', { config }),
  checkIpNow: () => invoke<IpGuardStatus>('check_ip_now'),
  clearIpGuardEvents: () => invoke<void>('clear_ip_guard_events'),
  ackIpGuardUnread: () => invoke<void>('ack_ip_guard_unread'),
  getCpuGuardStatus: () => invoke<CpuGuardStatus>('get_cpu_guard_status'),
  saveCpuGuardConfig: (config: CpuGuardConfig) =>
    invoke<CpuGuardStatus>('save_cpu_guard_config', { config }),
  releaseCpuGuardNow: () => invoke<number>('release_cpu_guard_now'),
  clearCpuGuardEvents: () => invoke<void>('clear_cpu_guard_events'),
  diagnoseStutterNow: (windowMs = 450) =>
    invoke<StutterDiagnosisSnapshot>('diagnose_stutter_now', { windowMs }),
  getCargoJobsStatus: () => invoke<CargoJobsStatus>('get_cargo_jobs_status'),
  getCursorGuardStatus: () => invoke<CursorGuardStatus>('get_cursor_guard_status'),
  saveCursorGuardConfig: (config: CursorGuardConfig) =>
    invoke<CursorGuardStatus>('save_cursor_guard_config', { config }),
  unlockCursorNow: () => invoke<CursorUnlockResult>('unlock_cursor_now'),
  inspectCursorNow: () => invoke<CursorSnapshot>('inspect_cursor_now'),
  scanWindowsBySize: (
    targetW: number,
    targetH: number,
    tolerance = 40,
    includeHidden = true,
  ) =>
    invoke<CursorWindowMatch[]>('scan_windows_by_size', {
      targetW,
      targetH,
      tolerance,
      includeHidden,
    }),
  scanCursorSuspectProcesses: () =>
    invoke<CursorBinarySuspect[]>('scan_cursor_suspect_processes'),
  clearCursorGuardEvents: () => invoke<void>('clear_cursor_guard_events'),
  getBluetoothStatus: () => invoke<BluetoothGuardStatus>('get_bluetooth_status'),
  refreshBluetoothDevices: (emitAlerts = false) =>
    invoke<BluetoothGuardStatus>('refresh_bluetooth_devices', { emitAlerts }),
  saveBluetoothConfig: (config: BluetoothGuardConfig) =>
    invoke<BluetoothGuardStatus>('save_bluetooth_config', { config }),
  clearBluetoothEvents: () => invoke<void>('clear_bluetooth_events'),
  setBluetoothPanelActive: (active: boolean) =>
    invoke<void>('set_bluetooth_panel_active', { active }),
  probeIcmpPing: (host: string, timeoutMs = 1500) =>
    invoke<PingProbeResult>('probe_icmp_ping', { host, timeoutMs }),
  runIcmpTraceroute: (host: string, maxHops = 20, timeoutMs = 1000, probesPerHop = 3) =>
    invoke<TracerouteResult>('run_icmp_traceroute', {
      host,
      maxHops,
      timeoutMs,
      probesPerHop,
    }),
  cancelIcmpTraceroute: () => invoke<void>('cancel_icmp_traceroute'),
  sampleCursorColor: (gridRadius = 5) =>
    invoke<ColorSampleResult>('sample_cursor_color', { gridRadius }),
  listSystemFonts: (force = false) =>
    cachedInvoke(
      'quicktools:fonts',
      TTL_LONG,
      () => invoke<SystemFontEntry[]>('list_system_fonts'),
      force,
    ),
  clipboardQuickAction: (mode: 'plain' | 'clear') =>
    invoke<ClipboardActionResult>('clipboard_quick_action', { mode }),
  getCodexReport: () => invoke<CodexReport>('get_codex_report'),
  checkCodexNow: (web: boolean) => invoke<void>('check_codex_now', { web }),
  setCodexMonitor: (enabled: boolean) => invoke<void>('set_codex_monitor', { enabled }),
  clearCodexHistory: () => invoke<void>('clear_codex_history'),
  getProxyTrafficStatus: () => invoke<ProxyTrafficStatus>('get_proxy_traffic_status'),
  saveProxyTrafficConfig: (config: ProxyTrafficConfig) =>
    invoke<ProxyTrafficStatus>('save_proxy_traffic_config', { config }),
  getProxyTrafficReport: (range: ProxyTrafficRange | string = 'today') =>
    invoke<ProxyTrafficReport>('get_proxy_traffic_report', { range }),
  testProxyController: (url: string, secret = '') =>
    invoke<ProxyControllerTestResult>('test_proxy_controller', { url, secret }),
  clearProxyTrafficHistory: () => invoke<ProxyTrafficStatus>('clear_proxy_traffic_history'),
  getInspectorConfig: () => invoke<InspectorConfigStatus>('get_inspector_config'),
  saveInspectorConfig: (input: InspectorConfigSaveInput) =>
    invoke<InspectorConfigStatus>('save_inspector_config', { input }),
  testInspectorKeys: () => invoke<InspectorKeyTestResult>('test_inspector_keys'),
  inspectSuspiciousUrl: (url: string, forceRescan = false) =>
    invoke<LinkInspectReport>('inspect_suspicious_url', { url, forceRescan }),
  inspectSuspiciousFile: (path: string, runCloudHash = true, runDefender = false) =>
    invoke<FileInspectReport>('inspect_suspicious_file', {
      path,
      runCloudHash,
      runDefender,
    }),
  scanFileDefenderNow: (path: string, expectedSha256: string) =>
    invoke<FileDefenderScanResult>('scan_file_defender_now', { path, expectedSha256 }),
  cancelInspectorScan: () => invoke<void>('cancel_inspector_scan'),
  listInspectorHistory: () => invoke<InspectorHistoryItem[]>('list_inspector_history'),
  clearInspectorHistory: () => invoke<void>('clear_inspector_history'),
  openInspectorExternalUrl: (url: string) =>
    invoke<void>('open_inspector_external_url', { url }),
  restartAsAdmin: (openRoute?: string | null) =>
    invoke<string>('restart_as_admin', { openRoute: openRoute ?? null }),
  minimizeToTrayOnly: () => {
    clearAllCache();
    return invoke<void>('minimize_to_tray_only');
  },
  quitApp: () => invoke<void>('quit_app'),
};
