import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { api, formatApiError } from '../api';
import type {
  DnsBenchResult,
  FileLockReport,
  HealthCheckStatus,
  NtpProbeResult,
  RouteId,
  SpaceAnalysisResult,
  SpeedTestResult,
  SystemRepairResult,
} from '../types';
import { appStore } from './app.svelte';

export interface ActiveTaskBadge {
  id: string;
  label: string;
  detail?: string;
  route: RouteId;
  tab: string | null;
  navLabel?: string;
  cancellable?: boolean;
  onCancel?: () => void;
}

const EMPTY_HEALTH_STATUS: HealthCheckStatus = {
  runId: 0,
  running: false,
  includeWinget: false,
  completedSteps: 0,
  totalSteps: 0,
  elapsedMs: 0,
  steps: [],
  partialItems: [],
  report: null,
  error: null,
  cancelled: false,
};

/**
 * Lightweight global background task hub.
 *
 * Keeps lazy route/tab unmounting intact (so idle WebView2 DOM memory stays minimal)
 * while persisting in-flight Promises, progress snapshots and latest results across
 * route/tab switches — and across close-to-tray WebView2 recreation for Rust-backed
 * single-flight health checks.
 */
class TaskStore {
  // 1. One-click health check (Rust single-flight + streaming progress)
  healthOpen = $state(false);
  healthIncludeWinget = $state(false);
  healthCleaningSafe = $state(false);
  healthStatus = $state<HealthCheckStatus>({ ...EMPTY_HEALTH_STATUS });

  // 2. Speed test
  speedSelectedNode = $state('auto');
  speedDurationSecs = $state(6);
  speedIncludeUpload = $state(false);
  speedRunning = $state(false);
  speedLatest = $state<SpeedTestResult | null>(null);
  speedHistory = $state<SpeedTestResult[]>([]);

  // 3. System repair (DISM / SFC / WinSxS — can run 2-10 minutes)
  repairRunningOp = $state<string | null>(null);
  repairRunningTitle = $state<string | null>(null);
  repairRunningEta = $state<string | null>(null);
  repairLastResult = $state<SystemRepairResult | null>(null);
  repairShowRaw = $state(false);

  // 4. Disk space & large file analyzer
  spaceScanRoot = $state('C:\\');
  spaceLoading = $state(false);
  spaceRes = $state<SpaceAnalysisResult | null>(null);
  spaceView = $state<'dirs' | 'files'>('dirs');

  // 5. Hardware cache cleaning
  cacheCleaning = $state(false);
  cacheCleaningCount = $state(0);

  // 6. DNS latency benchmark
  dnsBenching = $state(false);
  dnsResults = $state<DnsBenchResult[]>([]);

  // 7. NTP time sync probe
  ntpProbing = $state(false);
  ntpCustomHost = $state('');
  ntpProbes = $state<NtpProbeResult[]>([]);

  // 8. File locksmith scan
  lockPath = $state('');
  lockScanning = $state(false);
  lockReport = $state<FileLockReport | null>(null);

  private unlistenHealth: UnlistenFn | null = null;
  private initialized = false;
  private lastNotifiedHealthRunId = 0;
  private healthObservedRunningId = 0;
  private spaceReqSeq = 0;
  private lockReqSeq = 0;

  activeBadges = $derived.by<ActiveTaskBadge[]>(() => {
    const list: ActiveTaskBadge[] = [];
    if (this.healthStatus.running) {
      const done = this.healthStatus.completedSteps;
      const total = this.healthStatus.totalSteps || 6;
      list.push({
        id: 'health',
        label: '电脑体检中',
        detail: `${done}/${total}`,
        route: 'overview',
        tab: 'health',
        navLabel: '一键综合体检',
        cancellable: true,
        onCancel: () => void this.cancelHealthCheck(),
      });
    }
    if (this.healthCleaningSafe) {
      list.push({
        id: 'health-clean',
        label: '正在清理安全缓存',
        route: 'overview',
        tab: 'health',
        navLabel: '一键综合体检',
      });
    }
    if (this.speedRunning) {
      list.push({
        id: 'speedtest',
        label: '宽带测速中',
        detail: `${this.speedDurationSecs}s`,
        route: 'network',
        tab: 'speed',
        navLabel: '一键宽带测速',
      });
    }
    if (this.repairRunningOp) {
      list.push({
        id: 'sys-repair',
        label: this.repairRunningTitle ?? '系统修复执行中',
        detail: this.repairRunningEta ?? undefined,
        route: 'system',
        tab: 'repair',
        navLabel: '系统急救与修复',
      });
    }
    if (this.spaceLoading) {
      list.push({
        id: 'disk-space',
        label: '分析磁盘空间',
        detail: this.spaceScanRoot,
        route: 'hardware',
        tab: 'space',
        navLabel: '空间与大文件分析',
      });
    }
    if (this.cacheCleaning) {
      list.push({
        id: 'cache-clean',
        label: '清理应用缓存',
        detail: `${this.cacheCleaningCount} 项`,
        route: 'hardware',
        tab: 'caches',
        navLabel: '应用缓存清理',
      });
    }
    if (this.dnsBenching) {
      list.push({
        id: 'dns-bench',
        label: 'DNS 延迟测速中',
        route: 'network',
        tab: 'diag-dns',
        navLabel: '网络诊断与 DNS',
      });
    }
    if (this.ntpProbing) {
      list.push({
        id: 'ntp-probe',
        label: 'NTP 时间源测速中',
        route: 'schedule',
        tab: 'ntp',
        navLabel: '时间同步校准',
      });
    }
    if (this.lockScanning) {
      list.push({
        id: 'file-lock',
        label: '排查文件占用中',
        route: 'toolbox',
        tab: 'filelock',
        navLabel: '文件占用排查',
      });
    }
    return list;
  });

  async init() {
    if (!appStore.inTauri || this.initialized) return;
    this.initialized = true;
    try {
      this.unlistenHealth = await listen<HealthCheckStatus>('windeck://health-progress', (ev) => {
        if (ev.payload) {
          this.applyHealthStatus(ev.payload, true);
        }
      });
    } catch {
      // Ignore listener failure
    }
    // Pure in-memory Rust mutex read (zero scans, zero network calls).
    try {
      const snap = await api.getHealthCheckStatus();
      this.applyHealthStatus(snap, false);
      if (snap.running) {
        this.healthObservedRunningId = snap.runId;
        this.healthIncludeWinget = snap.includeWinget;
        this.healthOpen = true;
      } else if (snap.report && snap.runId > 0) {
        this.lastNotifiedHealthRunId = snap.runId;
        this.healthIncludeWinget = snap.includeWinget;
      }
    } catch {
      // Ignore on preview/older backend
    }
  }

  destroy() {
    if (this.unlistenHealth) {
      this.unlistenHealth();
      this.unlistenHealth = null;
    }
    this.initialized = false;
  }

  private applyHealthStatus(next: HealthCheckStatus, allowToast: boolean) {
    // Ignore stale updates from older runIds
    if (next.runId < this.healthStatus.runId) return;
    this.healthStatus = next;
    if (next.running) {
      this.healthObservedRunningId = next.runId;
      return;
    }
    if (
      allowToast &&
      next.runId > 0 &&
      next.runId === this.healthObservedRunningId &&
      next.runId !== this.lastNotifiedHealthRunId
    ) {
      this.lastNotifiedHealthRunId = next.runId;
      if (next.cancelled) {
        appStore.pushToast('info', '已取消本次电脑体检');
      } else if (next.error) {
        appStore.pushToast('error', `一键体检失败：${next.error}`);
      } else if (next.report) {
        const rep = next.report;
        const secStr =
          rep.elapsedMs < 1000
            ? `${rep.elapsedMs} ms`
            : `${(rep.elapsedMs / 1000).toFixed(2)} 秒`;
        appStore.pushToast(
          'ok',
          `体检完成（耗时 ${secStr}）：${rep.dangerCount} 项需关注、${rep.warnCount} 项可优化`,
        );
      }
    }
  }

  async startHealthCheck(includeWinget = this.healthIncludeWinget) {
    if (!appStore.inTauri) return;
    this.healthOpen = true;
    this.healthIncludeWinget = includeWinget;
    if (this.healthStatus.running) return;
    try {
      const snap = await api.startHealthCheck(includeWinget);
      this.healthObservedRunningId = snap.runId;
      this.applyHealthStatus(snap, false);
    } catch (err) {
      appStore.pushToast('error', `一键体检启动失败：${formatApiError(err)}`);
    }
  }

  async cancelHealthCheck() {
    if (!appStore.inTauri || !this.healthStatus.running) return;
    try {
      const snap = await api.cancelHealthCheck();
      this.applyHealthStatus(snap, true);
    } catch (err) {
      appStore.pushToast('warn', `取消体检失败：${formatApiError(err)}`);
    }
  }

  async cleanHealthSafeCaches() {
    const rep = this.healthStatus.report;
    if (!appStore.inTauri || !rep || rep.safeCacheIds.length === 0 || this.healthCleaningSafe) {
      return;
    }
    this.healthCleaningSafe = true;
    try {
      const res = await api.executeAction('hardware.cache.clean', {
        ids: rep.safeCacheIds,
      });
      appStore.pushToast('ok', res.message);
      await appStore.refreshAudits();
      await this.startHealthCheck(this.healthIncludeWinget);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      this.healthCleaningSafe = false;
    }
  }

  async startSpeedTest() {
    if (!appStore.inTauri || this.speedRunning) return;
    const node = this.speedSelectedNode;
    const dur = this.speedDurationSecs;
    const upload = node === 'cloudflare' && this.speedIncludeUpload;
    this.speedRunning = true;
    try {
      const res = await api.runSpeedTest(node, dur, upload);
      this.speedLatest = res;
      this.speedHistory = await api.listSpeedtestHistory().catch(() => [res, ...this.speedHistory]);
      appStore.pushToast(
        'ok',
        `测速完成：下载 ${res.downloadMbps.toFixed(1)} Mbps（约 ${res.downloadMbPerSec.toFixed(1)} MB/s）`,
      );
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      this.speedRunning = false;
    }
  }

  async runSystemRepair(op: string, title: string, eta: string, isSimple: boolean) {
    if (!appStore.inTauri || this.repairRunningOp) return;
    this.repairRunningOp = op;
    this.repairRunningTitle = title;
    this.repairRunningEta = eta;
    try {
      const res = await api.executeAction('system.repair.run', { op });
      const data = res.after as Partial<SystemRepairResult> | undefined;
      if (data && typeof data.summary === 'string') {
        this.repairLastResult = {
          op: data.op ?? op,
          label: data.label ?? title,
          exitCode: data.exitCode ?? 0,
          elapsedSecs: data.elapsedSecs ?? 0,
          summary: data.summary,
          output: data.output ?? '',
          rebootRecommended: Boolean(data.rebootRecommended),
        };
        this.repairShowRaw = !isSimple;
      }
      await Promise.all([appStore.refreshElevation(), appStore.refreshAudits()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      this.repairRunningOp = null;
      this.repairRunningTitle = null;
      this.repairRunningEta = null;
    }
  }

  async runDiskSpaceScan(target = this.spaceScanRoot) {
    const clean = target.trim();
    if (!appStore.inTauri || !clean) return;
    this.spaceScanRoot = clean;
    const seq = ++this.spaceReqSeq;
    this.spaceLoading = true;
    try {
      const res = await api.analyzeDiskSpace(clean);
      if (seq === this.spaceReqSeq) {
        this.spaceRes = res;
      }
    } catch (err) {
      if (seq === this.spaceReqSeq) {
        appStore.pushToast('error', `空间分析失败：${formatApiError(err)}`);
      }
    } finally {
      if (seq === this.spaceReqSeq) {
        this.spaceLoading = false;
      }
    }
  }

  async cleanSelectedCaches(ids: string[], onDone?: () => Promise<void>) {
    if (!appStore.inTauri || ids.length === 0 || this.cacheCleaning) return;
    this.cacheCleaning = true;
    this.cacheCleaningCount = ids.length;
    try {
      const res = await api.executeAction('hardware.cache.clean', { ids });
      appStore.pushToast('ok', res.message);
      await Promise.all([appStore.refreshElevation(), appStore.refreshAudits()]);
      if (onDone) await onDone();
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      this.cacheCleaning = false;
      this.cacheCleaningCount = 0;
    }
  }

  async runDnsBench() {
    if (!appStore.inTauri || this.dnsBenching) return;
    this.dnsBenching = true;
    try {
      const rows = await api.benchmarkDns();
      this.dnsResults = rows;
      const top = rows.find((d) => d.reachable);
      if (top) {
        appStore.pushToast('ok', `DNS 测速完成，最快：${top.label} (${top.avgMs} ms)`);
      }
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      this.dnsBenching = false;
    }
  }

  async runNtpProbe() {
    if (!appStore.inTauri || this.ntpProbing) return;
    this.ntpProbing = true;
    try {
      const rows = await api.probeNtpServers(this.ntpCustomHost.trim() || undefined);
      this.ntpProbes = rows;
      const best = rows.find((p) => p.reachable);
      if (best) {
        appStore.pushToast('info', `测速完成，最快节点：${best.label} (${best.rttMs} ms)`);
      }
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      this.ntpProbing = false;
    }
  }

  async scanFileLocks(path = this.lockPath) {
    const clean = path.trim();
    if (!appStore.inTauri || !clean) return;
    this.lockPath = clean;
    const seq = ++this.lockReqSeq;
    this.lockScanning = true;
    try {
      const rep = await api.findFileLocks(clean);
      if (seq === this.lockReqSeq) {
        this.lockReport = rep;
      }
    } catch (err) {
      if (seq === this.lockReqSeq) {
        appStore.pushToast('error', formatApiError(err));
      }
    } finally {
      if (seq === this.lockReqSeq) {
        this.lockScanning = false;
      }
    }
  }
}

export const taskStore = new TaskStore();
