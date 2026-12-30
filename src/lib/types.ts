export type RiskLevel = 'safe' | 'elevated' | 'high';

export type ElevationMode = 'window' | 'single';

export type KeepAwakeMode = 'off' | 'system_only' | 'system_and_display';

export interface ApiErrorPayload {
  code: string;
  message: string;
  needsElevation?: boolean;
}

export interface ElevationStatus {
  active: boolean;
  isSelfElevated: boolean;
  mode: ElevationMode;
  ttlSecs: number;
  remainingSecs: number;
  workerPid: number | null;
  actionsExecuted: number;
}

export type UiMode = 'simple' | 'expert';

export type AppLanguage = 'zh-CN' | 'en-US';

export type GlassTint = 'dusk' | 'titanium' | 'warm';

export type WindowBackdrop = 'acrylic' | 'mica' | 'solid';

export interface AppSettings {
  theme: 'system' | 'light' | 'dark';
  glassTint: GlassTint;
  decorationMode: 'auto' | 'seasons' | 'off';
  windowBackdrop: WindowBackdrop;
  uiMode: UiMode;
  language: AppLanguage;
  closeToTray: boolean;
  destroyWebviewOnClose: boolean;
  elevationMode: ElevationMode;
  elevationTtlSecs: number;
  lanApiEnabled: boolean;
  lanApiPort: number;
  autoCheckUpdates: boolean;
  backgroundDownloadOptIn: boolean;
  updateCheckIntervalSeconds: number;
}

export interface ActionSpec {
  id: string;
  module: string;
  title: string;
  description: string;
  risk: RiskLevel;
  requiresElevation: boolean;
  reversible: boolean;
}

export interface ActionPreview {
  actionId: string;
  title: string;
  summary: string;
  requiresElevation: boolean;
  risk: RiskLevel;
  before: unknown;
  after: unknown;
  changed: boolean;
}

export type AuditStatus =
  | 'success'
  | 'noop'
  | 'failed'
  | 'failed_reverted'
  | 'partial_failed'
  | 'rolled_back'
  | 'rollback_failed'
  | string;

export interface ActionResult {
  auditId: string;
  snapshotId: string | null;
  actionId: string;
  status: AuditStatus;
  message: string;
  elevated: boolean;
  before: unknown;
  after: unknown;
  rollbackAvailable: boolean;
}

export interface AuditEntry {
  id: string;
  timestamp: string;
  module: string;
  actionId: string;
  title: string;
  risk: RiskLevel;
  elevated: boolean;
  status: AuditStatus;
  summary: string;
  beforeJson: string;
  afterJson: string;
  snapshotId: string | null;
  rolledBack: boolean;
  errorMessage: string | null;
}

export interface StartupCounts {
  hkcuRun: number;
  hklmRun: number;
  hklmRunWow64: number;
  totalRegistryRun: number;
}

export interface PowerCapabilitiesSummary {
  supportsS3: boolean;
  supportsHibernate: boolean;
  hiberFilePresent: boolean;
  fastStartupEnabled: boolean | null;
  hasBattery: boolean;
  supportsS0ModernStandby: boolean;
  rdpEnabled: boolean | null;
}

export interface SystemOverview {
  appVersion: string;
  appInstallMode: 'portable' | 'nsis' | string;
  computerName: string;
  osProductName: string;
  osDisplayVersion: string;
  osBuild: string;
  boardVendor: string;
  boardProduct: string;
  cpuName: string;
  uptimeSecs: number;
  memoryTotalBytes: number;
  memoryUsedBytes: number;
  memoryLoadPercent: number;
  appWorkingSetBytes: number;
  isProcessElevated: boolean;
  keepAwakeMode: KeepAwakeMode;
  power: PowerCapabilitiesSummary;
  startupCounts: StartupCounts;
  dbPath: string;
  dbSizeBytes: number;
  auditCount: number;
  snapshotCount: number;
  sandboxNote: string;
}

export type NativeToolId =
  | 'task_manager'
  | 'task_scheduler'
  | 'services'
  | 'device_manager'
  | 'disk_management'
  | 'event_viewer'
  | 'resource_monitor'
  | 'group_policy'
  | 'registry_editor'
  | 'power_options'
  | 'network_adapters'
  | 'firewall'
  | 'system_properties'
  | 'environment_variables'
  | 'sound_settings'
  | 'display_settings'
  | 'windows_update'
  | 'windows_security'
  | 'bluetooth_settings'
  | 'installed_apps'
  | 'recycle_bin'
  | 'storage_settings'
  | 'input_languages'
  | 'advanced_keyboard'
  | 'keyboard_accessibility'
  | 'pinyin_keys'
  | 'startup_folder_user';

export type RouteId =
  | 'overview'
  | 'startup'
  | 'power'
  | 'schedule'
  | 'services'
  | 'network'
  | 'streaming'
  | 'display'
  | 'software'
  | 'security'
  | 'system'
  | 'hardware'
  | 'toolbox'
  | 'audit'
  | 'settings';

export type StartupSource =
  | 'hkcu_run'
  | 'hkcu_run_once'
  | 'hkcu_run_wow64'
  | 'hkcu_run_once_wow64'
  | 'hkcu_policy_run'
  | 'hklm_run'
  | 'hklm_run_once'
  | 'hklm_run_wow64'
  | 'hklm_run_once_wow64'
  | 'hklm_policy_run'
  | 'folder_user'
  | 'folder_common'
  | 'scheduled_task'
  | 'uwp_task';

export interface StartupItem {
  id: string;
  name: string;
  displayName: string;
  friendlyDesc: string;
  category: 'app' | 'updater' | 'hardware' | 'system' | string;
  advice: 'safe_to_disable' | 'recommend_disable' | 'recommend_keep' | 'neutral' | string;
  adviceLabel: string;
  source: StartupSource;
  sourceLabel: string;
  command: string;
  targetPath: string | null;
  targetExists: boolean;
  enabled: boolean;
  requiresElevation: boolean;
  location: string;
  publisherOrAuthor: string | null;
  triggerInfo: string | null;
  delay: string | null;
  runElevated: boolean;
  isSystemTask: boolean;
  canToggle: boolean;
  canDelete: boolean;
  rawKey: string;
  rawName: string;
}

export interface StartupInventory {
  items: StartupItem[];
  totalCount: number;
  enabledCount: number;
  disabledCount: number;
  brokenCount: number;
  hiddenSystemTasksCount: number;
  bySource: Record<string, number>;
}

export interface PowerPlanInfo {
  guid: string;
  name: string;
  active: boolean;
  isUltimate: boolean;
}

export interface PowerAcSettings {
  videoIdleSecs: number;
  standbyIdleSecs: number;
  hibernateIdleSecs: number;
  diskIdleSecs: number;
  rtcWake: number;
  cpuMinPct: number;
  cpuMaxPct: number;
  usbSelectiveSuspend: number;
  pcieAspm: number;
  powerButtonAction: number;
  sleepButtonAction: number;
  consoleLockOnWake: number;
}

export interface WakeDeviceInfo {
  name: string;
  armed: boolean;
  category: string;
}

export interface PowerDiagnostics {
  lastWake: string;
  wakeTimers: string;
  requests: string;
  requestsElevated: boolean;
}

export interface PowerStateSnapshot {
  plans: PowerPlanInfo[];
  activePlanGuid: string;
  activePlanName: string;
  hasUltimatePlan: boolean;
  ac: PowerAcSettings;
  caps: PowerCapabilitiesSummary;
  hiberFileBytes: number | null;
  hiberFileMode: string;
  keepAwakeMode: KeepAwakeMode;
  wakeDevices: WakeDeviceInfo[];
  diagnostics: PowerDiagnostics;
  unsupportedNotes: string[];
}

export type ScheduledActionKind =
  | 'shutdown'
  | 'restart'
  | 'sleep'
  | 'hibernate'
  | 'display_off'
  | 'wake_only';

export type InstantPowerAction =
  | 'lock'
  | 'display_off'
  | 'sleep'
  | 'hibernate'
  | 'sign_out'
  | 'shutdown'
  | 'restart'
  | 'restart_uefi'
  | 'restart_recovery'
  | 'cancel_shutdown';

export interface ManagedScheduleTask {
  name: string;
  fullPath: string;
  enabled: boolean;
  state: string;
  description: string;
  triggerSummary: string;
  wakeToRun: boolean;
  runOnlyIfIdle: boolean;
  nextRunTime: string | null;
  lastRunTime: string | null;
  lastTaskResult: number | null;
  actionCommand: string;
}

export interface PendingPowerCountdown {
  action: string;
  label: string;
  targetEpochSecs: number;
  remainingSecs: number;
  force: boolean;
}

export interface NicWolStatus {
  name: string;
  description: string;
  status: string;
  macAddress: string;
  linkSpeed: string;
  ipv4: string[];
  wakeArmed: boolean;
  magicPacket: string | null;
  magicPacketS5: string | null;
  wakeOnPattern: string | null;
  eee: string | null;
}

export interface WolReadinessAudit {
  boardLabel: string;
  fastStartupEnabled: boolean | null;
  rtcWakeAc: number;
  hibernateEnabled: boolean;
  supportsS3: boolean;
  nics: NicWolStatus[];
}

export interface ScheduleStateSnapshot {
  tasks: ManagedScheduleTask[];
  pendingCountdown: PendingPowerCountdown | null;
  wol: WolReadinessAudit;
}

// ==================== Module D: Services & Task Scheduler ====================

export interface ServiceEntry {
  name: string;
  displayName: string;
  friendlyDesc: string;
  vendorGroup: 'third_party' | 'microsoft';
  state: string;
  startMode: 'auto' | 'delayed' | 'manual' | 'disabled' | string;
  pathName: string;
  startName: string;
  pid: number;
  protected: boolean;
  advice: 'recommend_keep' | 'safe_to_manual' | 'recommend_disable' | 'neutral';
  adviceLabel: string;
}

export interface ScheduledTaskEntry {
  name: string;
  taskPath: string;
  fullPath: string;
  group: 'pccontrol' | 'third_party' | 'microsoft';
  enabled: boolean;
  state: string;
  description: string;
  friendlyDesc: string;
  author: string;
  triggerSummary: string;
  nextRunTime: string | null;
  lastRunTime: string | null;
  lastTaskResult: number | null;
  actionCommand: string;
}

export interface ServicesSnapshot {
  services: ServiceEntry[];
  totalServices: number;
  runningThirdParty: number;
  hiddenMicrosoftServices: number;
  tasks: ScheduledTaskEntry[];
  hiddenMicrosoftTasks: number;
}

// ==================== Module E: Network & Remote ====================

export interface NetAdapterInfo {
  name: string;
  description: string;
  friendlyType: string;
  status: string;
  enabled: boolean;
  macAddress: string;
  linkSpeed: string;
  ifIndex: number;
  ipv4: string[];
  gateway: string[];
  dnsServers: string[];
  dnsIsDhcp: boolean;
  wakeArmed: boolean;
  magicPacket: string | null;
  magicPacketS5: string | null;
  wakeOnPattern: string | null;
  eee: string | null;
}

export interface SystemProxyInfo {
  enabled: boolean;
  server: string;
  overrideList: string;
}

export interface HostsRuleLine {
  ip: string;
  host: string;
  comment: string;
  enabled: boolean;
}

export interface HostsGroup {
  name: string;
  rules: HostsRuleLine[];
}

export interface HostsInfo {
  path: string;
  rawContent: string;
  groups: HostsGroup[];
}

export interface PortEntry {
  protocol: string;
  localAddr: string;
  localPort: number;
  state: string;
  pid: number;
  processName: string;
  exePath: string | null;
  isProtected: boolean;
}

export interface FirewallRuleInfo {
  name: string;
  displayName: string;
  enabled: boolean;
  protocol: string;
  localPort: string;
}

export interface FirewallSummary {
  domainEnabled: boolean | null;
  privateEnabled: boolean | null;
  publicEnabled: boolean | null;
  managedRules: FirewallRuleInfo[];
}

export interface WolTarget {
  id: string;
  name: string;
  mac: string;
  broadcast: string;
  port: number;
}

export interface NetworkSnapshot {
  adapters: NetAdapterInfo[];
  proxy: SystemProxyInfo;
  hosts: HostsInfo;
  ports: PortEntry[];
  rdpEnabled: boolean;
  rdpPort: number;
  firewall: FirewallSummary;
  bluetoothStatus: string;
  bluetoothDevices: number;
  wolTargets: WolTarget[];
}

// ==================== Module F: Display & Audio ====================

export interface SavedTargetSignal {
  pixelRate: number;
  hsyncNum: number;
  hsyncDen: number;
  vsyncNum: number;
  vsyncDen: number;
  activeCx: number;
  activeCy: number;
  totalCx: number;
  totalCy: number;
  videoStandard: number;
  scanLineOrdering: number;
}

export interface DisplayModeOption {
  width: number;
  height: number;
  refreshHz: number;
}

export interface MonitorInfo {
  monitorKey: string;
  displayNumber: number;
  deviceName: string;
  friendlyName: string;
  edidName: string;
  outputTech: string;
  monitorDevicePath: string;
  adapterDevicePath: string;
  targetId: number;
  sourceId: number;
  adapterName: string;
  isVirtual: boolean;
  virtualHint: string | null;
  isPrimary: boolean;
  attached: boolean;
  width: number;
  height: number;
  refreshHz: number;
  refreshNum: number;
  refreshDen: number;
  rotation: number;
  scaling: number;
  scanLineOrdering: number;
  preferredWidth: number;
  preferredHeight: number;
  cloneGroup: number | null;
  targetSignal: SavedTargetSignal | null;
  posX: number;
  posY: number;
  availableModes: DisplayModeOption[];
  ddcSupported: boolean;
  brightness: number | null;
  brightnessMin: number;
  brightnessMax: number;
  contrast: number | null;
  contrastMin: number;
  contrastMax: number;
}

export interface DisplayPresetEntry {
  deviceName: string;
  friendlyName: string;
  width: number;
  height: number;
  refreshHz: number;
  posX: number;
  posY: number;
  isPrimary: boolean;
  monitorKey: string;
  monitorDevicePath: string;
  adapterDevicePath: string;
  targetId: number;
  sourceId: number;
  edidName: string;
  outputTech: string;
  displayNumber: number;
  enabled: boolean;
  refreshNum: number;
  refreshDen: number;
  rotation: number;
  scaling: number;
  scanLineOrdering: number;
  isVirtual: boolean;
  cloneGroup: number | null;
  targetSignal: SavedTargetSignal | null;
}

export interface DisplayLayoutPreset {
  id: string;
  name: string;
  description: string;
  createdAt: string;
  updatedAt: string | null;
  schemaVersion: number;
  note: string;
  monitors: DisplayPresetEntry[];
}

export interface AudioDeviceInfo {
  id: string;
  name: string;
  isDefault: boolean;
  volumePct: number;
  muted: boolean;
}

export interface AudioAppSession {
  pid: number;
  sessionKey: string;
  displayName: string;
  processName: string;
  volumePct: number;
  muted: boolean;
  isSystemSounds: boolean;
  deviceId: string;
  deviceName: string;
  routedDeviceId: string | null;
  isActive: boolean;
}

export interface DisplayAudioSnapshot {
  monitors: MonitorInfo[];
  presets: DisplayLayoutPreset[];
  nightLightEnabled: boolean | null;
  hdrHint: string;
  audioOutputs: AudioDeviceInfo[];
  audioInputs: AudioDeviceInfo[];
  appSessions: AudioAppSession[];
  appRoutingSupported: boolean;
}

export interface InputMethodLiveState {
  activeTip: string | null;
  caps: boolean;
  num: boolean;
  leftShift: boolean;
  rightShift: boolean;
  ctrl: boolean;
  alt: boolean;
}

export interface InputMethodSnapshot {
  languages: {
    methods: { id: string; language: string; name: string }[];
    perWindow: boolean;
    legacyBar: boolean;
  } | null;
  defaultTip: string | null;
  shortcuts: { language: string | null; layout: string | null; legacy: string | null } | null;
  service: { name: string; state: string; disabled: boolean } | null;
  ctfmon: boolean | null;
  weTypeSettings: boolean;
  keyboard: {
    toggleTone: boolean | null;
    sticky: boolean | null;
    stickyShortcut: boolean | null;
    filter: boolean | null;
    filterShortcut: boolean | null;
  };
}

// ==================== Module H: System Tweaks & WSL2 ====================

export interface PathEntry {
  raw: string;
  expanded: string;
  exists: boolean;
  isDuplicate: boolean;
}

export interface AppearanceTweaks {
  classicContextMenu: boolean;
  classicContextMenuPartial?: boolean;
  win1126h2MenuEngine?: boolean;
  classicTerminalMenu?: boolean;
  windowsTerminalInstalled?: boolean;
  modernMenuDemoteTopBar?: boolean;
  modernMenuMoveProperties?: boolean;
  modernMenuShowMore?: boolean;
  modernMenuShowSendto?: boolean;
  showFileExtensions: boolean;
  showHiddenFiles: boolean;
  appLightTheme: boolean;
  systemLightTheme: boolean;
  taskbarAlignLeft: boolean;
  taskbarEndTask: boolean;
  explorerLaunchToPc: boolean;
  explorerFullPath: boolean;
  gameModeEnabled: boolean;
}

export interface SystemPerfTweaks {
  hagsEnabled: boolean;
  mpoDisabled: boolean;
  vbsEnabled: boolean | null;
  hvciEnabled: boolean | null;
}

export interface WslDistro {
  name: string;
  state: string;
  version: string;
  isDefault: boolean;
}

export interface WslConfigData {
  memory: string;
  processors: string;
  swap: string;
  autoMemoryReclaim: string;
  networkingMode: string;
  dnsTunneling: boolean;
  sparseVhd: boolean;
  guiApplications: boolean;
  rawContent: string;
}

export interface WslSnapshot {
  installed: boolean;
  distros: WslDistro[];
  configPath: string;
  configExists: boolean;
  config: WslConfigData;
}

export interface TweaksSnapshot {
  userPath: PathEntry[];
  systemPath: PathEntry[];
  appearance: AppearanceTweaks;
  perf: SystemPerfTweaks;
  wsl: WslSnapshot;
}

// ==================== Module G: Security & Windows Update ====================

export interface LoginSecurityInfo {
  requirePasswordOnWake: boolean;
  screenLockTimeoutSecs: number;
  screenSaverSecure: boolean;
}

export interface UacInfo {
  level: number;
  consentPromptAdmin: number;
  promptOnSecureDesktop: number;
}

export interface WindowsUpdateInfo {
  pausedUntil: string | null;
  activeHoursStart: number;
  activeHoursEnd: number;
  noAutoRebootWithUsers: boolean;
}

export interface DefenderInfo {
  available: boolean;
  realTimeEnabled: boolean | null;
  exclusionPaths: string[];
  note: string | null;
}

export interface PrivacyTweaks {
  clipboardHistory: boolean;
  advertisingId: boolean;
  startRecommendations: boolean;
  lockScreenTips: boolean;
  windowsTips: boolean;
  gameBarEnabled: boolean;
  quietNotifications: boolean;
  bingSearchEnabled: boolean;
  copilotEnabled: boolean;
  recallEnabled: boolean;
  explorerSyncAds: boolean;
  settingsAds: boolean;
  tailoredExperiences: boolean;
}

export interface SecurityPolicyTweaks {
  telemetryMinimal: boolean;
  deviceMetadataBlocked: boolean;
}

export interface SecuritySnapshot {
  login: LoginSecurityInfo;
  uac: UacInfo;
  windowsUpdate: WindowsUpdateInfo;
  defender: DefenderInfo;
  privacy: PrivacyTweaks;
  policyTweaks: SecurityPolicyTweaks;
}

// ==================== Module I: Telemetry & Scene Profiles ====================

export interface DiskUsageInfo {
  drive: string;
  totalBytes: number;
  freeBytes: number;
  usedBytes: number;
  usedPercent: number;
}

export interface LiveTelemetry {
  cpuUsagePercent: number;
  logicalCores: number;
  memoryTotalBytes: number;
  memoryUsedBytes: number;
  memoryLoadPercent: number;
  disks: DiskUsageInfo[];
  gpuNames: string[];
  activeNetLabel: string;
  activeNetSpeed: string;
  activeNetIpv4: string;
  activePowerPlan: string;
}

export interface SceneProfile {
  id: string;
  name: string;
  description: string;
  badge: string;
  icon: string;
  builtin: boolean;
  powerPlan: string | null;
  keepAwake: KeepAwakeMode | null;
  videoIdleSecs: number | null;
  standbyIdleSecs: number | null;
  windowsTheme: string | null;
  ecoqosAuto?: boolean | null;
  updatedAt: string | null;
}

export interface DashboardExtra {
  telemetry: LiveTelemetry;
  profiles: SceneProfile[];
  lastAppliedProfileId: string | null;
  favorites: FavoriteItem[];
  recent: HistoryItem[];
  externalTools: ExternalToolEntry[];
  ecoqosActive: boolean;
}

// ==================== Module B+: EcoQoS ====================

export interface EcoQosProcessItem {
  pid: number;
  name: string;
  workingSetBytes: number;
  throttled: boolean;
  whitelisted: boolean;
  isProtected: boolean;
  isForeground: boolean;
}

export interface EcoQosSnapshot {
  autoEnabled: boolean;
  foregroundPid: number | null;
  foregroundName: string | null;
  throttledCount: number;
  whitelist: string[];
  processes: EcoQosProcessItem[];
}

// ==================== Module C+: NTP Time Sync ====================

export interface NtpPresetServer {
  host: string;
  label: string;
  desc: string;
}

export interface NtpProbeResult {
  host: string;
  label: string;
  reachable: boolean;
  rttMs: number | null;
  offsetMs: number | null;
  error: string | null;
}

export interface TimeSyncSnapshot {
  currentServer: string;
  serviceRunning: boolean;
  serviceStartType: string;
  localTimeIso: string;
  statusSummary: string;
  rawStatus: string;
  presets: NtpPresetServer[];
}

// ==================== Module E+: Wi-Fi, DNS Bench, IP, Traffic ====================

export interface WifiProfileSecret {
  ssid: string;
  auth: string;
  cipher: string;
  password: string | null;
  note: string | null;
}

export interface DnsBenchResult {
  label: string;
  desc: string;
  primary: string;
  secondary: string;
  reachable: boolean;
  avgMs: number | null;
  minMs: number | null;
}

export interface PublicIpInfo {
  ip: string;
  location: string;
  source: string;
}

export interface NicTrafficCounter {
  alias: string;
  description: string;
  inOctets: number;
  outOctets: number;
  linkSpeedBps: number;
  isUp: boolean;
}

export interface ActiveNetConnection {
  protocol: string;
  localAddr: string;
  remoteAddr: string;
  state: string;
  pid: number;
  processName: string;
}

export interface TrafficSample {
  timestampMs: number;
  interfaces: NicTrafficCounter[];
  connections: ActiveNetConnection[];
}

// ==================== Module H+: Env Vars & Context Menu ====================

export interface EnvVarEntry {
  name: string;
  value: string;
  expanded: string;
  isExpandSz: boolean;
  scope: 'user' | 'system' | string;
  overridesSystem: boolean;
}

export type ContextMenuMode = 'visible' | 'shift' | 'hidden';

export interface ContextMenuItem {
  id: string;
  group: string;
  groupLabel: string;
  kind: 'shell' | 'shellex' | 'shellnew' | 'sendto' | 'winx' | string;
  label: string;
  friendlyDesc: string;
  enabled: boolean;
  mode: ContextMenuMode | string;
  supportsShift: boolean;
  contexts: string[];
  publisher: string;
  clsid: string;
  command: string;
  location: string;
  scope: string;
  requiresElevation: boolean;
  isSystemBuiltin: boolean;
  recommendedHide: boolean;
  isCustom: boolean;
  locked: boolean;
  restoreMode: 'visible' | 'shift' | null;
}

// ==================== Module G+: Cert Blocker ====================

export interface DisallowedCertInfo {
  thumbprint: string;
  subject: string;
  friendlyPublisher: string;
  issuer: string;
  notAfter: string;
  scope: 'machine' | 'user' | string;
  certBase64: string;
}

export interface FileCertPreview {
  path: string;
  signed: boolean;
  status: string;
  subject: string;
  friendlyPublisher: string;
  issuer: string;
  thumbprint: string;
  notAfter: string;
  certBase64: string;
  isMicrosoftWarning: boolean;
  alreadyBlocked: boolean;
}

// ==================== Module K: Software, DriverStore, Features & Runtimes ====================

export interface BrowserHandler {
  browserId: string | null;
  name: string;
}

export interface DefaultBrowserSnapshot {
  browsers: { id: string; name: string }[];
  http: BrowserHandler | null;
  https: BrowserHandler | null;
}

export interface DesktopCacheGroup {
  id: string;
  paths: string[];
  sizeBytes: number;
  fileCount: number;
}

export interface InstalledAppItem {
  registrationId: string;
  estimatedBytes: number | null;
  uninstall: 'winget' | 'windows' | 'protected';
  name: string;
  version: string;
  publisher: string;
  installDate: string;
  installLocation: string;
  wingetId: string | null;
  availableVersion: string | null;
  scope: string;
}

export interface WingetUpgradeItem {
  name: string;
  id: string;
  currentVersion: string;
  availableVersion: string;
  source: string;
}

export interface WingetSearchItem {
  name: string;
  id: string;
  version: string;
  source: string;
}

export interface DriverPackageItem {
  publishedName: string;
  originalName: string;
  provider: string;
  className: string;
  classLabel: string;
  version: string;
  date: string;
  isInUse: boolean;
  activeDevices: string[];
  sizeBytes: number;
  superseded: boolean;
}

export interface DriverStoreSnapshot {
  drivers: DriverPackageItem[];
  totalSizeBytes: number;
  reclaimableBytes: number;
  unusedCount: number;
}

export interface WindowsOptionalFeature {
  name: string;
  label: string;
  friendlyDesc: string;
  enabled: boolean;
  rawState: string;
  needsReboot: boolean;
  safeToggle: boolean;
}

export interface RuntimeCheckItem {
  id: string;
  label: string;
  category: string;
  installed: boolean;
  versionDetail: string;
  friendlyDesc: string;
  wingetId: string | null;
}

export interface FeaturesRuntimesSnapshot {
  features: WindowsOptionalFeature[];
  runtimes: RuntimeCheckItem[];
  wingetAvailable: boolean;
}

// ==================== Module L: Disk SMART, Space, App Caches & Memory ====================

export interface DiskSmartInfo {
  friendlyName: string;
  serialMasked: string;
  serialRaw: string;
  mediaType: string;
  busType: string;
  healthStatus: string;
  healthLabel: string;
  sizeBytes: number;
  temperatureC: number | null;
  wearPercent: number | null;
  remainingLifePercent: number | null;
  powerOnHours: number | null;
  readErrors: number | null;
  writeErrors: number | null;
  firmwareVersion?: string | null;
  availableSparePercent?: number | null;
  dataReadBytes?: number | null;
  dataWrittenBytes?: number | null;
  powerCycles?: number | null;
  unsafeShutdowns?: number | null;
  mediaErrors?: number | null;
  criticalWarning?: number | null;
  friendlyDesc: string;
}

export interface LogicalVolumeTrimInfo {
  driveLetter: string;
  label: string;
  fileSystem: string;
  totalBytes: number;
  freeBytes: number;
  usedPercent: number;
}

export interface DiskHealthSnapshot {
  physicalDisks: DiskSmartInfo[];
  volumes: LogicalVolumeTrimInfo[];
}

export type SpaceKind = 'system' | 'apps' | 'games' | 'downloads' | 'media' | 'builds' | 'packages'
  | 'projects' | 'chats' | 'virtual' | 'models' | 'personal' | 'data' | 'trash' | 'other';

export interface SpaceProgress {
  files: number;
  bytes: number;
  folders: number;
  skipped: number;
  elapsedMs: number;
  categories: { category: SpaceKind; sizeBytes: number }[];
}

export interface SpaceEntry {
  category: SpaceKind;
  name: string;
  path: string;
  sizeBytes: number;
  fileCount: number;
  percentOfParent: number;
  isDir: boolean;
  extension: string;
}

export interface SpaceAnalysisResult {
  root: string;
  totalScannedBytes: number;
  totalFiles: number;
  elapsedMs: number;
  truncated: boolean;
  cancelled: boolean;
  skipped: number;
  linked: number;
  hardlinks: number;
  logical: boolean;
  categories: { category: SpaceKind; sizeBytes: number; locations: SpaceEntry[] }[];
  directories: SpaceEntry[];
  largestFiles: SpaceEntry[];
}

export interface AppCacheItem {
  paths: string[];
  partial: boolean;
  id: string;
  category: string;
  label: string;
  friendlyDesc: string;
  path: string;
  sizeBytes: number;
  fileCount: number;
  exists: boolean;
  canClean: boolean;
  needsElevation: boolean;
  safeDefault: boolean;
  advice: string;
}

export interface ProcessMemoryItem {
  pid: number;
  name: string;
  workingSetBytes: number;
  privateBytes: number;
  sharePercent: number;
  exePath: string | null;
  isProtected: boolean;
}

export interface MemorySnapshot {
  totalBytes: number;
  usedBytes: number;
  availableBytes: number;
  loadPercent: number;
  commitTotalBytes: number;
  commitLimitBytes: number;
  pagedPoolBytes: number;
  nonPagedPoolBytes: number;
  processCount: number;
  topProcesses: ProcessMemoryItem[];
}

// ==================== Module M: File Locksmith, Window Manager, External Tools & UX ====================

export interface FileLockHolder {
  pid: number;
  processName: string;
  appName: string;
  serviceName: string | null;
  appType: string;
  exePath: string | null;
  workingSetBytes: number;
  restartable: boolean;
  isProtected: boolean;
}

export interface FileLockReport {
  targetPath: string;
  isDir: boolean;
  scannedFiles: number;
  holders: FileLockHolder[];
  note: string | null;
}

export interface ManagedWindowInfo {
  hwnd: number;
  title: string;
  className: string;
  pid: number;
  processName: string;
  visible: boolean;
  hiddenByUs: boolean;
  minimized: boolean;
  maximized: boolean;
  topmost: boolean;
  clickThrough: boolean;
  borderless: boolean;
  opacityPct: number;
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface WindowManagerSnapshot {
  windows: ManagedWindowInfo[];
  screenWidth: number;
  screenHeight: number;
  hiddenByUsCount: number;
}

export interface ExternalToolEntry {
  id: string;
  name: string;
  category: string;
  description: string;
  exePath: string;
  args: string;
  workingDir: string;
  runAsAdmin: boolean;
  exists: boolean;
  publisher: string | null;
}

export interface ExeMetaPreview {
  path: string;
  suggestedName: string;
  description: string;
  publisher: string | null;
  exists: boolean;
}

export interface FavoriteItem {
  id: string;
  route: RouteId;
  tab: string | null;
  label: string;
  desc: string;
}

export interface HistoryItem {
  route: RouteId;
  tab: string | null;
  label: string;
  visitedAt: string;
}

export type DashboardSectionId =
  | 'shortcuts'
  | 'telemetry'
  | 'guards'
  | 'widgets'
  | 'scenes'
  | 'keep_awake'
  | 'recent';

export type DashboardWidgetKind =
  | 'ext_tool'
  | 'ext_tools_group'
  | 'sub_tool'
  | 'native_tool'
  | 'peripheral_battery'
  | 'proxy_traffic'
  | 'cursor_guard'
  | 'quick_tools'
  | 'all_disks'
  | 'power_actions'
  | 'system_brief'
  | 'favorites_grid'
  | 'calendar'
  | 'mijia'
  | 'weather'
  | 'note';

export type DashboardWidgetSize = 'sm' | 'md' | 'lg';

export type DashboardWidgetAccent =
  | 'auto'
  | 'blue'
  | 'green'
  | 'purple'
  | 'amber'
  | 'teal'
  | 'rose';

export interface DashboardWidgetItem {
  id: string;
  kind: DashboardWidgetKind;
  target: string;
  size: DashboardWidgetSize;
  accent: DashboardWidgetAccent;
  customTitle: string | null;
  noteText: string | null;
}

export interface DashboardLayoutConfig {
  sectionOrder: DashboardSectionId[];
  hiddenSections: DashboardSectionId[];
  widgets: DashboardWidgetItem[];
}

export interface ConfigImportSummary {
  importedKeys: string[];
  profilesCount: number;
  message: string;
}

// ==================== Tier-1 Expansion: Repair, Crash Logs, Specs, UWP, Migration, Health, SpeedTest ====================

export interface SystemRepairResult {
  op: string;
  label: string;
  exitCode: number;
  elapsedSecs: number;
  summary: string;
  output: string;
  rebootRecommended: boolean;
}

export interface MinidumpFileInfo {
  fileName: string;
  path: string;
  sizeBytes: number;
  modifiedAt: string;
  kind: string;
}

export interface ExhaustionDetails {
  ids: number[];
  tsMs: number | null;
  commit: number | null;
  limit: number | null;
  errorCode: number | null;
  processes: { name: string; pid: number; bytes: number; started: string | null }[];
}

export interface CrashEventEntry {
  memory: ExhaustionDetails | null;
  id: string;
  timestamp: string;
  category: 'bsod' | 'power' | 'gpu_tdr' | 'hardware' | 'app' | 'memory' | string;
  categoryLabel: string;
  eventId: number;
  source: string;
  title: string;
  stopCode: string | null;
  stopName: string | null;
  suspectedModule: string | null;
  friendlyAdvice: string;
  rawMessage: string;
}

export interface CrashLogSnapshot {
  days: number;
  minidumpDir: string;
  dumpFiles: MinidumpFileInfo[];
  events: CrashEventEntry[];
  bsodCount: number;
  powerLossCount: number;
  gpuResetCount: number;
  hardwareErrCount: number;
  appCrashCount: number;
  memoryExhaustionCount: number;
  memoryDiagnosticCount: number;
  summaryText: string;
  note: string | null;
}

export interface RamModuleSpec {
  slot: string;
  manufacturer: string;
  partNumber: string;
  capacityBytes: number;
  speedMhz: number;
  memoryType: string;
}

export interface GpuSpecItem {
  name: string;
  driverVersion: string;
  driverDate: string;
  vramText: string;
  resolution: string;
  isVirtual: boolean;
}

export interface MonitorSpecItem {
  manufacturer: string;
  model: string;
  year: number | null;
  resolution: string;
}

export interface DiskSpecItem {
  model: string;
  sizeBytes: number;
  interfaceType: string;
  mediaType: string;
  firmware: string;
}

export interface NicSpecItem {
  name: string;
  description: string;
  macAddress: string;
  speedLabel: string;
  status: string;
}

export interface HardwareSpecSheet {
  generatedAt: string;
  computerName: string;
  osName: string;
  osVersion: string;
  osBuild: string;
  osArch: string;
  installDate: string;
  cpuName: string;
  cpuCores: number;
  cpuThreads: number;
  cpuMaxMhz: number;
  boardVendor: string;
  boardProduct: string;
  biosVendor: string;
  biosVersion: string;
  biosDate: string;
  totalRamBytes: number;
  ramModules: RamModuleSpec[];
  gpus: GpuSpecItem[];
  monitors: MonitorSpecItem[];
  disks: DiskSpecItem[];
  nics: NicSpecItem[];
  plainText: string;
  markdownText: string;
}

export interface UwpAppItem {
  name: string;
  packageFullName: string;
  displayName: string;
  publisher: string;
  version: string;
  friendlyDesc: string;
  tier: 'safe' | 'caution' | 'locked' | string;
  tierLabel: string;
  category: string;
  nonRemovable: boolean;
  isSystemCore: boolean;
  storeUrl: string | null;
  reinstallHint: string;
}

export interface WingetExportPreviewItem {
  packageId: string;
  version: string | null;
  source: string;
  alreadyInstalled: boolean;
}

export interface WingetExportPreview {
  filePath: string;
  exportedAt: string | null;
  packages: WingetExportPreviewItem[];
  totalCount: number;
  missingCount: number;
}

export interface HealthCheckItem {
  id: string;
  category: string;
  title: string;
  status: 'ok' | 'warn' | 'danger' | 'info' | string;
  statusLabel: string;
  summary: string;
  detail: string;
  actionLabel: string | null;
  targetRoute: RouteId | null;
  targetTab: string | null;
  reclaimableBytes: number;
}

export interface HealthCheckReport {
  scannedAt: string;
  elapsedMs: number;
  okCount: number;
  warnCount: number;
  dangerCount: number;
  infoCount: number;
  totalReclaimableBytes: number;
  safeCacheIds: string[];
  safeCacheBytes: number;
  wingetChecked: boolean;
  items: HealthCheckItem[];
}

export interface HealthCheckStepState {
  id: string;
  label: string;
  state: 'running' | 'done' | 'cancelled' | 'error' | string;
  elapsedMs: number | null;
}

export interface HealthCheckStatus {
  runId: number;
  running: boolean;
  includeWinget: boolean;
  completedSteps: number;
  totalSteps: number;
  elapsedMs: number;
  steps: HealthCheckStepState[];
  partialItems: HealthCheckItem[];
  report: HealthCheckReport | null;
  error: string | null;
  cancelled: boolean;
}

export interface SpeedTestNode {
  id: string;
  label: string;
  region: string;
  desc: string;
  supportsUpload: boolean;
}

export interface ActiveNetRouteInfo {
  kind: 'ethernet' | 'wifi' | 'vpn' | 'other' | 'offline' | string;
  kindLabel: string;
  adapterName: string;
  adapterDesc: string;
  linkSpeed: string;
  linkSpeedMbps: number | null;
  ipv4: string;
  gateway: string;
  wifiSsid: string | null;
  wifiSignalPct: number | null;
  wifiStandard: string | null;
  underlyingLabel: string | null;
  proxyEnabled: boolean;
  proxyServer: string;
  warning: string | null;
}

export interface SpeedTestResult {
  id: string;
  testedAt: string;
  nodeId: string;
  nodeLabel: string;
  endpointHost: string;
  latencyMs: number;
  jitterMs: number;
  downloadMbps: number;
  downloadPeakMbps: number;
  downloadMbPerSec: number;
  downloadBytes: number;
  downloadSecs: number;
  uploadMbps: number | null;
  uploadMbPerSec: number | null;
  uploadBytes: number;
  samplesMbps: number[];
  bandwidthTier: string;
  friendlyVerdict: string;
  note: string | null;
  connectionKind?: string | null;
  connectionSummary?: string | null;
  proxyEnabled?: boolean | null;
}

// ==================== App Update Checker ====================

export interface ReleaseAssetInfo {
  name: string;
  sizeBytes: number;
  downloadUrl: string;
  kind: 'installer' | 'portable' | 'checksum' | 'other' | string;
}

export interface UpdateCheckResult {
  currentVersion: string;
  latestVersion: string;
  latestTag: string;
  hasUpdate: boolean;
  isAhead: boolean;
  releaseName: string;
  publishedAt: string | null;
  releaseNotes: string;
  releaseUrl: string;
  repoUrl: string;
  assets: ReleaseAssetInfo[];
  checkedAt: string;
  sourceUrl: string;
  installMode: 'portable' | 'nsis' | string;
  recommendedAssetName: string | null;
}

export interface UpdateDownloadStatus {
  phase:
    | 'idle'
    | 'fetching_checksum'
    | 'downloading'
    | 'verifying'
    | 'ready'
    | 'failed'
    | 'cancelled'
    | string;
  tag: string | null;
  assetName: string | null;
  assetKind: 'installer' | 'portable' | string | null;
  downloadedBytes: number;
  totalBytes: number;
  speedBytesPerSec: number;
  sha256Verified: boolean;
  sha256Actual: string | null;
  sha256Expected: string | null;
  savedPath: string | null;
  error: string | null;
  access: 'direct' | 'switchToStandard' | 'manual' | 'policy' | 'readOnly' | 'launchFailed';
  canApply: boolean;
  applyMode: 'portable' | 'nsis' | string | null;
}

export interface UpdateOverviewStatus {
  currentVersion: string;
  installMode: 'portable' | 'nsis' | string;
  latest: UpdateCheckResult | null;
  download: UpdateDownloadStatus;
  lastCheckTs: number;
  snoozedUntilTs: number;
  skippedTag: string | null;
  hasAvailableUpdate: boolean;
  isStagedReady: boolean;
  shouldShowBanner: boolean;
  checking: boolean;
}

// ==================== Continuous Memory Monitor & Auto-Release Guard ====================

export type MemoryReleaseMode = 'both' | 'working_set' | 'standby';

export interface CommitConfig {
  enabled: boolean;
  notify: boolean;
  thresholds: number[];
}

export interface CommitReading {
  tsMs: number;
  commit: number;
  limit: number;
  peak: number;
  available: number;
  paged: number;
  nonPaged: number;
  level: number;
  reason: 'percent' | 'remaining' | 'rapid' | 'unavailable';
}

export interface CommitUsage {
  name: string;
  pid: number | null;
  started: string | null;
  count: number;
  bytes: number;
  delta5: number | null;
  delta30: number | null;
  growing: boolean;
}

export interface CommitSnapshot {
  reading: CommitReading;
  delta5: number | null;
  delta30: number | null;
  total: number;
  measured: number;
  lowIntegrity: boolean;
  visible: number;
  processes: CommitUsage[];
  apps: CommitUsage[];
  suspects: CommitUsage[];
  event: boolean;
}

export interface CommitStatus {
  config: CommitConfig;
  current: CommitReading;
  latest: CommitSnapshot | null;
  error: string | null;
}

export interface MemoryGuardConfig {
  monitorEnabled: boolean;
  sampleIntervalSecs: number;
  autoReleaseEnabled: boolean;
  thresholdPercent: number;
  releaseMode: MemoryReleaseMode | string;
  sustainSecs: number;
  cooldownSecs: number;
  fallbackToWorkingSet: boolean;
  excludeProcesses: string[];
  showTrayPercent: boolean;
  showTopbarPill: boolean;
}

export interface MemorySamplePoint {
  tsMs: number;
  loadPercent: number;
  usedBytes: number;
  availableBytes: number;
  totalBytes: number;
  commitBytes: number;
  commitLimitBytes: number;
  commitPeakBytes: number;
  pagedPoolBytes: number;
  nonPagedPoolBytes: number;
  cacheBytes: number;
  released: boolean;
}

export interface MemoryGuardEvent {
  id: string;
  timestamp: string;
  triggerLoadPercent: number;
  afterLoadPercent: number;
  beforeUsedBytes: number;
  afterUsedBytes: number;
  freedBytes: number;
  requestedMode: string;
  actualMode: 'both' | 'working_set' | 'standby' | 'skipped' | string;
  trimmedProcesses: number;
  purgedStandby: boolean;
  note: string;
}

export interface MemoryGuardStatus {
  config: MemoryGuardConfig;
  running: boolean;
  canSilentDeepRelease: boolean;
  isSelfElevated: boolean;
  current: MemorySamplePoint;
  samples: MemorySamplePoint[];
  aboveThresholdSecs: number;
  cooldownRemainingSecs: number;
  totalAutoReleases: number;
  totalFreedBytes: number;
  lastEvent: MemoryGuardEvent | null;
  events: MemoryGuardEvent[];
}

export interface MemoryGuardTick {
  running: boolean;
  monitorEnabled: boolean;
  autoReleaseEnabled: boolean;
  thresholdPercent: number;
  showTopbarPill: boolean;
  showTrayPercent: boolean;
  canSilentDeepRelease: boolean;
  isSelfElevated: boolean;
  current: MemorySamplePoint;
  aboveThresholdSecs: number;
  cooldownRemainingSecs: number;
  totalAutoReleases: number;
  totalFreedBytes: number;
  newEvent: MemoryGuardEvent | null;
}

// ==================== Floating Desktop Status Ball ====================

export type FloatBallStyle = 'capsule' | 'orb';
export type FloatBallTheme = 'auto' | 'dark' | 'light';
export type FloatBallTempSource = 'auto' | 'gpu' | 'ssd';
export type FloatBallIpDisplay = 'auto' | 'cn' | 'public' | 'lan';
export type FloatBallDoubleClickAction = 'open_memory' | 'trim_memory' | 'open_overview' | 'open_ip';

export interface FloatBallConfig {
  enabled: boolean;
  style: FloatBallStyle | string;
  theme: FloatBallTheme | string;
  tempSource: FloatBallTempSource | string;
  doubleClickAction: FloatBallDoubleClickAction | string;
  intervalSecs: number;
  opacityPercent: number;
  autoScale: boolean;
  scalePercent: number;
  alwaysOnTop: boolean;
  snapToEdge: boolean;
  locked: boolean;
  clickThrough: boolean;
  showIp: boolean;
  ipDisplay: FloatBallIpDisplay | string;
  maskIp: boolean;
  posX: number | null;
  posY: number | null;
}

export interface FloatBallTelemetry {
  ramPercent: number;
  ramUsedBytes: number;
  ramTotalBytes: number;
  cpuPercent: number;
  gpuTempC: number | null;
  gpuUtilPercent: number | null;
  gpuName: string | null;
  ssdTempC: number | null;
  displayTempC: number | null;
  displayTempLabel: string;
  cnIp: string | null;
  cnIpCountry: string | null;
  cnIpLocation: string | null;
  publicIp: string | null;
  publicIpCountry: string | null;
  publicIpLocation: string | null;
  lanIp: string | null;
  lanAdapter: string | null;
  tunIp: string | null;
  tunAdapter: string | null;
  lastChangedKind: string | null;
  displayIp: string | null;
  displayIpLabel: string;
  ipOnline: boolean;
  ipMismatch: boolean;
  effectiveScalePercent?: number;
}

export interface FloatBallStatus {
  config: FloatBallConfig;
  running: boolean;
  telemetry: FloatBallTelemetry;
  nvmlAvailable: boolean;
  nvmeTempAvailable: boolean;
  cpuTempNote: string;
}

// ==================== Continuous IP Change Monitor (IpGuard) ====================

export type IpProbeMode = 'both' | 'cn' | 'global';

export interface IpGuardConfig {
  enabled: boolean;
  intervalSecs: number;
  watchPublic: boolean;
  watchLan: boolean;
  probeMode: IpProbeMode | string;
  notifyWindows: boolean;
  notifyFloatBall: boolean;
  notifyToast: boolean;
  soundOnChange: boolean;
  maskIpInUi: boolean;
  expectedCnIp: string;
  expectedPublicIp: string;
}

export interface IpChangeEvent {
  id: string;
  timestamp: string;
  kind: 'cn' | 'public' | 'lan' | string;
  oldIp: string | null;
  newIp: string;
  oldLocation: string;
  newLocation: string;
  source: string;
  prevDurationSecs: number | null;
  expectedMismatch: boolean;
  note: string;
}

export interface IpGuardSnapshot {
  cnIp: string | null;
  cnLocation: string;
  cnCountry: string | null;
  cnSource: string | null;
  cnSince: string | null;
  cnOnline: boolean;
  cnError: string | null;
  cnConsecutiveFailures: number;
  cnExpectedMismatch: boolean;
  publicIp: string | null;
  publicLocation: string;
  publicCountry: string | null;
  publicSource: string | null;
  publicSince: string | null;
  publicOnline: boolean;
  publicError: string | null;
  lanIp: string | null;
  lanAdapter: string | null;
  lanIsTun: boolean;
  lanSince: string | null;
  tunIp: string | null;
  tunAdapter: string | null;
  lastChangedKind: string | null;
  lastCheckedAt: string | null;
  lastError: string | null;
  consecutiveFailures: number;
  online: boolean;
  expectedMismatch: boolean;
  unreadChanges: number;
}

export interface IpGuardStatus {
  config: IpGuardConfig;
  running: boolean;
  nextCheckInSecs: number;
  snapshot: IpGuardSnapshot;
  totalChanges: number;
  events: IpChangeEvent[];
}

export interface IpGuardTick {
  running: boolean;
  nextCheckInSecs: number;
  snapshot: IpGuardSnapshot;
  totalChanges: number;
  newEvents: IpChangeEvent[];
}

// ==================== Smart CPU Anti-Stutter Guard & Stutter Diagnosis ====================

export type CpuThrottleMode = 'below_normal' | 'ecoqos' | 'idle';

export interface CpuGuardConfig {
  enabled: boolean;
  sampleIntervalMs: number;
  triggerCpuPercent: number;
  releaseCpuPercent: number;
  sustainSecs: number;
  groupMinCpuPercent: number;
  throttleMode: CpuThrottleMode | string;
  reserveCores: number;
  protectForeground: boolean;
  alwaysThrottleRules: string[];
  whitelist: string[];
}

export interface CpuSamplePoint {
  tsMs: number;
  cpuPercent: number;
  engaged: boolean;
  throttledCount: number;
  commitRatioPct: number;
}

export interface ActiveThrottledGroup {
  name: string;
  pidCount: number;
  cpuPercent: number;
  reason: 'auto' | 'rule' | string;
  mode: string;
  affinityLimited: boolean;
}

export interface CpuGuardEvent {
  id: string;
  timestamp: string;
  kind: 'engage' | 'release' | 'rule' | string;
  cpuPercent: number;
  summary: string;
  groups: string[];
  affectedPids: number;
  reservedCores: number;
  mode: string;
}

export interface CpuGuardStatus {
  config: CpuGuardConfig;
  running: boolean;
  engaged: boolean;
  logicalCores: number;
  recommendedReserveCores: number;
  isSelfElevated: boolean;
  aboveSustainSecs: number;
  activeThrottledPids: number;
  skippedElevatedPids: number;
  activeGroups: ActiveThrottledGroup[];
  totalInterventions: number;
  current: CpuSamplePoint;
  samples: CpuSamplePoint[];
  events: CpuGuardEvent[];
}

export interface CpuGuardTick {
  running: boolean;
  engaged: boolean;
  aboveSustainSecs: number;
  activeThrottledPids: number;
  skippedElevatedPids: number;
  activeGroups: ActiveThrottledGroup[];
  totalInterventions: number;
  current: CpuSamplePoint;
  newEvent: CpuGuardEvent | null;
}

export interface GroupedProcessStat {
  name: string;
  instanceCount: number;
  pids: number[];
  cpuPercent: number;
  workingSetBytes: number;
  commitBytes: number;
  ioBytesPerSec: number;
  isProtected: boolean;
  isThrottled: boolean;
  isWhitelisted: boolean;
  isRuleTarget: boolean;
  tag: string | null;
}

export interface HookSuspectItem {
  name: string;
  instanceCount: number;
  category: string;
  note: string;
  workingSetBytes: number;
  whitelisted: boolean;
}

export interface StutterFinding {
  id: string;
  severity: 'ok' | 'warn' | 'high' | string;
  title: string;
  detail: string;
  actionLabel: string | null;
  actionTarget: string | null;
}

export interface StutterDiagnosisSnapshot {
  sampledAt: string;
  sampleWindowMs: number;
  logicalCores: number;
  totalCpuPercent: number;
  ramLoadPercent: number;
  ramUsedBytes: number;
  ramTotalBytes: number;
  commitBytes: number;
  commitLimitBytes: number;
  commitRatioToPhys: number;
  compressedMemoryBytes: number;
  processCount: number;
  usedNtQuery: boolean;
  groupedProcesses: GroupedProcessStat[];
  hookSuspects: HookSuspectItem[];
  findings: StutterFinding[];
}

export interface CargoJobsStatus {
  cargoInstalled: boolean;
  configPath: string;
  configExists: boolean;
  currentJobs: number | null;
  logicalCores: number;
  recommendedJobs: number;
}

// ==================== Cursor Clip Guard & Unlocker ====================

export type CursorHotkeyPreset =
  | 'ctrl_alt_shift_u'
  | 'ctrl_alt_u'
  | 'ctrl_alt_f12'
  | 'ctrl_alt_home';

export interface ScreenRect {
  left: number;
  top: number;
  right: number;
  bottom: number;
  width: number;
  height: number;
}

export interface MonitorRectInfo {
  deviceName: string;
  isPrimary: boolean;
  monitor: ScreenRect;
  work: ScreenRect;
}

export interface CursorWindowMatch {
  hwnd: number;
  pid: number;
  processName: string;
  exePath: string;
  className: string;
  title: string;
  visible: boolean;
  cloaked: boolean;
  isChild: boolean;
  windowRect: ScreenRect;
  clientRect: ScreenRect | null;
  matchKind: string;
  score: number;
}

export interface CursorGuardConfig {
  enabled: boolean;
  pollIntervalMs: number;
  autoUnlock: boolean;
  autoUnlockDelayMs: number;
  ignoreFullscreenForeground: boolean;
  hotkeyEnabled: boolean;
  hotkeyPreset: CursorHotkeyPreset | string;
  beepOnUnlock: boolean;
  whitelist: string[];
}

export interface CursorLockEvent {
  id: string;
  timestamp: string;
  dateTime: string;
  kind:
    | 'detected'
    | 'auto_unlocked'
    | 'manual_unlocked'
    | 'hotkey_unlocked'
    | 'tray_unlocked'
    | 'released'
    | string;
  clipRect: ScreenRect;
  virtualRect: ScreenRect;
  cursorX: number;
  cursorY: number;
  durationMs: number | null;
  repeatCount: number;
  unlocked: boolean;
  skippedReason: string | null;
  suspectProcess: string | null;
  suspectPid: number | null;
  suspectConfidence: 'high' | 'medium' | 'low' | 'unknown' | string;
  foreground: CursorWindowMatch | null;
  captureWindow: CursorWindowMatch | null;
  underCursor: CursorWindowMatch | null;
  matchedWindows: CursorWindowMatch[];
  summary: string;
}

export interface CursorSnapshot {
  sampledAt: string;
  isClipped: boolean;
  isFullMonitorClip: boolean;
  clipRect: ScreenRect;
  virtualRect: ScreenRect;
  cursorX: number;
  cursorY: number;
  monitors: MonitorRectInfo[];
  foreground: CursorWindowMatch | null;
  captureWindow: CursorWindowMatch | null;
  underCursor: CursorWindowMatch | null;
  matchedWindows: CursorWindowMatch[];
  suspectProcess: string | null;
  suspectPid: number | null;
  suspectConfidence: 'high' | 'medium' | 'low' | 'unknown' | string;
}

export interface CursorGuardStatus {
  config: CursorGuardConfig;
  running: boolean;
  hotkeyActive: boolean;
  hotkeyLabel: string;
  hotkeyError: string | null;
  isSelfElevated: boolean;
  totalDetections: number;
  totalUnlocks: number;
  snapshot: CursorSnapshot;
  events: CursorLockEvent[];
}

export interface CursorGuardTick {
  running: boolean;
  hotkeyActive: boolean;
  hotkeyError: string | null;
  totalDetections: number;
  totalUnlocks: number;
  snapshot: CursorSnapshot;
  newEvent: CursorLockEvent | null;
  updatedEvents: boolean;
}

export interface CursorBinarySuspect {
  processName: string;
  instanceCount: number;
  pids: number[];
  hasClipCursor: boolean;
  hasWindowsHook: boolean;
  matchedDlls: string[];
  category: string;
  whitelisted: boolean;
}

export interface CursorUnlockResult {
  wasClipped: boolean;
  unlocked: boolean;
  stillClipped: boolean;
  beforeRect: ScreenRect;
  afterRect: ScreenRect;
  virtualRect: ScreenRect;
  suspectProcess: string | null;
  suspectPid: number | null;
  message: string;
  event: CursorLockEvent | null;
}

// ==================== Wireless Peripheral Battery & Low-Battery Guard ====================

export type PeripheralTransport = 'bluetooth' | 'ble' | '2.4g' | 'usb' | 'xinput' | string;
export type PeripheralChargingStatus = 'unknown' | 'discharging' | 'charging' | 'full' | 'error' | string;

export interface BluetoothDeviceInfo {
  id: string;
  name: string;
  kind: 'audio' | 'phone' | 'mouse' | 'keyboard' | 'gamepad' | 'other' | string;
  connected: boolean;
  batteryPercent: number | null;
  isBle: boolean;
  lastConnected: string | null;
  isLow: boolean;
  ignored: boolean;
  transport: PeripheralTransport;
  protocol: string;
  chargingStatus: PeripheralChargingStatus;
  rechargeable: boolean | null;
  voltageMv: number | null;
  isApproximate: boolean;
  vidPid: string | null;
  batteryNote: string | null;
}

export interface BluetoothGuardConfig {
  enabled: boolean;
  intervalSecs: number;
  lowThresholdPct: number;
  onlyConnected: boolean;
  notifyWindows: boolean;
  notifyToast: boolean;
  includeWireless24g: boolean;
  ignoredIds: string[];
  hiddenIds?: string[];
  hiddenLabels?: Record<string, string>;
}

export interface BluetoothAlertEvent {
  id: string;
  timestamp: string;
  deviceId: string;
  deviceName: string;
  batteryPercent: number;
  thresholdPct: number;
  connected: boolean;
  summary: string;
}

export interface BluetoothGuardStatus {
  config: BluetoothGuardConfig;
  running: boolean;
  hotplugActive?: boolean;
  sampledAt: string;
  devices: BluetoothDeviceInfo[];
  lowCount: number;
  withBatteryCount: number;
  events: BluetoothAlertEvent[];
}

export interface BluetoothGuardTick {
  running: boolean;
  sampledAt: string;
  devices: BluetoothDeviceInfo[];
  lowCount: number;
  newEvents: BluetoothAlertEvent[];
}

export interface CodexProbe {
  http: number | null;
  error: number | null;
  ms: number;
}

export type CodexFinding =
  | 'reachable' | 'proxy' | 'network' | 'overseas' | 'dns' | 'tls'
  | 'official' | 'gateway' | 'access' | 'webSocket' | 'route' | 'limited';

export interface CodexSample {
  at: number;
  trigger: 'manual' | 'web' | 'periodic' | 'retry';
  finding: CodexFinding;
  evidence: {
    tun: boolean;
    systemProxy: boolean;
    localProxyOk: boolean | null;
    domestic: CodexProbe;
    overseas: CodexProbe;
    web: CodexProbe;
    withoutProxy: CodexProbe | null;
    websocket: CodexProbe | null;
    status: CodexProbe;
    official: {
      desktop: boolean | null;
      web: boolean | null;
      api: boolean | null;
    };
  };
}

export interface CodexEvent {
  start: number;
  end: number;
  retries: number;
  fallbacks: number;
  web: boolean;
  sample: CodexSample | null;
}

export interface CodexReport {
  enabled: boolean;
  checking: boolean;
  error: string | null;
  logsAvailable: boolean;
  events: CodexEvent[];
  total: number;
  failed: number;
  recent: CodexSample[];
}

// ==================== Continuous ICMP Ping & Traceroute ====================

export interface PingProbeResult {
  tsMs: number;
  host: string;
  resolvedIp: string | null;
  ok: boolean;
  rttMs: number | null;
  ttl: number | null;
  statusCode: number;
  statusText: string;
}

export interface TraceHopInfo {
  hop: number;
  ip: string | null;
  isPrivate: boolean;
  reachedTarget: boolean;
  sent: number;
  received: number;
  lossPct: number;
  lastMs: number | null;
  minMs: number | null;
  avgMs: number | null;
  maxMs: number | null;
  jitterMs: number | null;
}

export interface TracerouteResult {
  host: string;
  resolvedIp: string;
  reached: boolean;
  cancelled: boolean;
  elapsedMs: number;
  hops: TraceHopInfo[];
}

// ==================== On-Demand Quick Tools ====================

export interface ColorSampleResult {
  x: number;
  y: number;
  r: number;
  g: number;
  b: number;
  hex: string;
  rgbCss: string;
  hslCss: string;
  hsvCss: string;
  preferDarkText: boolean;
  gridSize: number;
  pixels: string[];
  captureHotkeyPressed: boolean;
  cancelKeyPressed: boolean;
}

export interface SystemFontEntry {
  family: string;
  isMonospace: boolean;
  supportsCjk: boolean;
  fontType: string;
}

export interface ClipboardActionResult {
  ok: boolean;
  message: string;
  charCount: number;
}

// ==================== Proxy / VPN Per-App Traffic Monitor & History ====================

export type ProxyTrafficMode = 'split' | 'global' | 'controller';
export type ProxyTrafficRange = 'today' | 'yesterday' | '7d' | '30d' | 'month' | 'all';

export interface ProxyTrafficConfig {
  enabled: boolean;
  mode: ProxyTrafficMode | string;
  controllerUrl: string;
  controllerSecret: string;
  pinnedTunAdapter: string;
  customProxyPorts: number[];
  customProxyProcesses: string[];
  dailyQuotaGb: number;
  monthlyQuotaGb: number;
  retentionDays: number;
  notifyOnQuota: boolean;
}

export interface ProxyTrafficTopology {
  tunAdapter: string | null;
  tunIps: string[];
  systemProxyEnabled: boolean;
  systemProxyServer: string;
  detectedProxyProcesses: string[];
  detectedProxyPorts: number[];
  availableTunAdapters: string[];
  isElevated: boolean;
  etwCapable: boolean;
}

export interface ProxyTrafficRatePoint {
  tsMs: number;
  proxyRxBps: number;
  proxyTxBps: number;
  directRxBps: number;
  directTxBps: number;
}

export interface ProxyTrafficAppStat {
  appKey: string;
  appName: string;
  appPath: string;
  proxyRx: number;
  proxyTx: number;
  directRx: number;
  directTx: number;
  lanRx: number;
  lanTx: number;
  liveProxyRxBps: number;
  liveProxyTxBps: number;
  liveDirectRxBps: number;
  liveDirectTxBps: number;
  activeConns: number;
  topNodes: string[];
  lastSeenAt: string;
}

export interface ProxyTrafficNodeStat {
  name: string;
  rx: number;
  tx: number;
}

export interface ProxyTrafficBucket {
  label: string;
  key: string;
  proxyRx: number;
  proxyTx: number;
  directRx: number;
  directTx: number;
  coreRx: number;
  coreTx: number;
}

export interface ProxyTrafficSummary {
  proxyRx: number;
  proxyTx: number;
  directRx: number;
  directTx: number;
  coreRx: number;
  coreTx: number;
  appCount: number;
}

export interface ProxyTrafficReport {
  range: ProxyTrafficRange | string;
  fromDay: string;
  toDay: string;
  summary: ProxyTrafficSummary;
  apps: ProxyTrafficAppStat[];
  series: ProxyTrafficBucket[];
}

export interface ProxyTrafficStatus {
  config: ProxyTrafficConfig;
  running: boolean;
  captureMode: 'idle' | 'etw_split' | 'etw_global' | 'controller_api' | 'fallback_nic' | string;
  statusNote: string;
  lastError: string | null;
  topology: ProxyTrafficTopology;
  liveProxyRxBps: number;
  liveProxyTxBps: number;
  liveDirectRxBps: number;
  liveDirectTxBps: number;
  liveCoreRxBps: number;
  liveCoreTxBps: number;
  today: ProxyTrafficSummary;
  month: ProxyTrafficSummary;
  history: ProxyTrafficRatePoint[];
  topLiveApps: ProxyTrafficAppStat[];
  topNodes: ProxyTrafficNodeStat[];
  quotaAlert: string | null;
}

export interface ProxyTrafficTick {
  running: boolean;
  captureMode: 'idle' | 'etw_split' | 'etw_global' | 'controller_api' | 'fallback_nic' | string;
  statusNote: string;
  lastError: string | null;
  topology: ProxyTrafficTopology;
  liveProxyRxBps: number;
  liveProxyTxBps: number;
  liveDirectRxBps: number;
  liveDirectTxBps: number;
  liveCoreRxBps: number;
  liveCoreTxBps: number;
  today: ProxyTrafficSummary;
  month: ProxyTrafficSummary;
  point: ProxyTrafficRatePoint;
  topLiveApps: ProxyTrafficAppStat[];
  topNodes: ProxyTrafficNodeStat[];
  quotaAlert: string | null;
}

export interface ProxyControllerTestResult {
  ok: boolean;
  version: string;
  activeConnections: number;
  message: string;
}

// ==================== Cloud Link & File Security Inspector ====================

export type InspectorVerdict = 'danger' | 'warn' | 'safe' | 'unknown';

export interface InspectorConfigStatus {
  urlscanConfigured: boolean;
  urlscanMasked: string;
  virustotalConfigured: boolean;
  virustotalMasked: string;
  urlscanVisibility: 'unlisted' | 'public' | string;
  dpapiProtected: boolean;
}

export interface InspectorConfigSaveInput {
  urlscanApiKey?: string | null;
  virustotalApiKey?: string | null;
  urlscanVisibility?: 'unlisted' | 'public' | null;
}

export interface InspectorKeyTestResult {
  urlscanOk: boolean | null;
  urlscanMessage: string;
  virustotalOk: boolean | null;
  virustotalMessage: string;
}

export interface InspectorFinding {
  severity: 'danger' | 'warn' | 'info' | 'ok' | string;
  title: string;
  detail: string;
  source: 'local' | 'urlscan' | 'virustotal' | 'defender' | string;
}

export interface UrlOfflineAnalysis {
  rawInput: string;
  normalizedUrl: string;
  validHttpUrl: boolean;
  scheme: string;
  host: string;
  registrableDomain: string;
  port: number | null;
  pathPreview: string;
  isIpLiteral: boolean;
  isPrivateOrLocal: boolean;
  isShortener: boolean;
  isIpGrabber: boolean;
  isRequestLogger: boolean;
  hasPunycode: boolean;
  hasCredentials: boolean;
  hasExecutableExt: boolean;
  findings: InspectorFinding[];
}

export interface UrlscanCloudReport {
  status: 'ok' | 'skipped' | 'error' | 'timeout' | 'cancelled' | string;
  message: string;
  scanId: string | null;
  visibility: string | null;
  reportUrl: string | null;
  scannedFrom: string | null;
  finalUrl: string | null;
  finalDomain: string | null;
  pageTitle: string | null;
  httpStatus: number | null;
  serverIp: string | null;
  serverCountryCode: string | null;
  serverCountryZh: string | null;
  serverCity: string | null;
  asnName: string | null;
  tlsIssuer: string | null;
  tlsAgeDays: number | null;
  requestsCount: number;
  uniqueIps: number;
  uniqueCountries: number;
  uniqueDomains: number;
  redirectChain: string[];
  overallScore: number;
  malicious: boolean;
  categoriesZh: string[];
  brands: string[];
  screenshotDataUrl: string | null;
  summaryZh: string;
}

export interface VtEngineHit {
  engine: string;
  category: string;
  categoryZh: string;
  resultRaw: string;
  resultZh: string;
}

export interface VirusTotalCloudReport {
  status: 'ok' | 'not_found' | 'skipped' | 'error' | 'timeout' | 'cancelled' | string;
  message: string;
  reportUrl: string | null;
  cachedHit: boolean;
  malicious: number;
  suspicious: number;
  harmless: number;
  undetected: number;
  timeout: number;
  totalEngines: number;
  reputation: number | null;
  finalUrl: string | null;
  pageTitle: string | null;
  threatLabel: string | null;
  lastAnalysisDate: string | null;
  flaggedEngines: VtEngineHit[];
  summaryZh: string;
}

export interface LinkInspectReport {
  id: string;
  checkedAt: string;
  elapsedMs: number;
  verdict: InspectorVerdict | string;
  verdictTitle: string;
  verdictSummary: string;
  adviceZh: string;
  offline: UrlOfflineAnalysis;
  urlscan: UrlscanCloudReport;
  virustotal: VirusTotalCloudReport;
  combinedFindings: InspectorFinding[];
}

export interface FileMotwInfo {
  present: boolean;
  zoneId: number | null;
  zoneLabelZh: string;
  referrerUrl: string | null;
  hostUrl: string | null;
}

export interface FileSignatureInfo {
  checked: boolean;
  signed: boolean;
  valid: boolean;
  status: string;
  statusZh: string;
  publisher: string;
  issuer: string;
  notAfter: string;
}

export interface FileDefenderScanResult {
  status: 'clean' | 'threat' | 'skipped' | 'error' | string;
  message: string;
  threatNames: string[];
  elapsedMs: number;
}

export interface FileInspectReport {
  id: string;
  checkedAt: string;
  elapsedMs: number;
  filePath: string;
  fileName: string;
  sizeBytes: number;
  extension: string;
  detectedMagicZh: string;
  sha256: string;
  verdict: InspectorVerdict | string;
  verdictTitle: string;
  verdictSummary: string;
  adviceZh: string;
  motw: FileMotwInfo;
  signature: FileSignatureInfo;
  zipEntriesChecked: number;
  extractedUrls: string[];
  virustotal: VirusTotalCloudReport;
  defender: FileDefenderScanResult;
  findings: InspectorFinding[];
}

export interface InspectorHistoryItem {
  id: string;
  checkedAt: string;
  kind: 'url' | 'file' | string;
  target: string;
  verdict: InspectorVerdict | string;
  verdictTitle: string;
  summary: string;
  vtMalicious: number;
  vtTotal: number;
  urlscanReportUrl: string | null;
  vtReportUrl: string | null;
}

export interface InspectorProgressEvent {
  phase: string;
  message: string;
  percent: number;
}
