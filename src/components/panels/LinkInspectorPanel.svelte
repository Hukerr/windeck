<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import {
    AlertTriangle,
    Check,
    CheckCircle2,
    Copy,
    ExternalLink,
    FileSearch,
    FolderOpen,
    Globe,
    History,
    KeyRound,
    Link2,
    Loader2,
    Lock,
    Maximize2,
    RefreshCw,
    ScanSearch,
    Shield,
    ShieldAlert,
    ShieldCheck,
    Trash2,
    X,
  } from 'lucide-svelte';
  import { api, formatApiError } from '../../lib/api';
  import { formatBytes } from '../../lib/format';
  import { appStore } from '../../lib/stores/app.svelte';
  import type {
    FileInspectReport,
    InspectorConfigStatus,
    InspectorFinding,
    InspectorHistoryItem,
    InspectorKeyTestResult,
    InspectorProgressEvent,
    LinkInspectReport,
    VirusTotalCloudReport,
  } from '../../lib/types';

  type SubTab = 'url' | 'file';

  let subTab = $state<SubTab>('url');
  let config = $state<InspectorConfigStatus | null>(null);
  let history = $state<InspectorHistoryItem[]>([]);
  let showKeyPanel = $state(false);

  // Key form inputs (blank means keep existing)
  let urlscanInput = $state('');
  let vtInput = $state('');
  let visibility = $state<'unlisted' | 'public'>('unlisted');
  let savingKeys = $state(false);
  let testingKeys = $state(false);
  let keyTest = $state<InspectorKeyTestResult | null>(null);

  // URL check state
  let urlInput = $state('');
  let forceRescan = $state(false);
  let urlBusy = $state(false);
  let urlReport = $state<LinkInspectReport | null>(null);
  let screenshotModal = $state(false);

  // File check state
  let filePath = $state('');
  let runCloudHash = $state(true);
  let runDefenderAuto = $state(false);
  let fileBusy = $state(false);
  let defenderBusy = $state(false);
  let fileReport = $state<FileInspectReport | null>(null);
  let copiedHash = $state(false);

  // Progress bar state
  let progress = $state<InspectorProgressEvent | null>(null);
  let unlistenProgress: UnlistenFn | null = null;

  let anyBusy = $derived(urlBusy || fileBusy);
  let cloudReadyCount = $derived(
    (config?.urlscanConfigured ? 1 : 0) + (config?.virustotalConfigured ? 1 : 0),
  );
  let urlVtBadge = $derived(urlReport ? vtStatusBadge(urlReport.virustotal) : null);
  let fileVtBadge = $derived(fileReport ? vtStatusBadge(fileReport.virustotal) : null);

  onMount(() => {
    if (!appStore.inTauri) return;
    void loadInitial();
    void listen<InspectorProgressEvent>('windeck://inspector-progress', (ev) => {
      progress = ev.payload;
    }).then((fn) => {
      unlistenProgress = fn;
    });
  });

  onDestroy(() => {
    if (unlistenProgress) {
      unlistenProgress();
      unlistenProgress = null;
    }
  });

  async function loadInitial() {
    try {
      const [cfg, hist] = await Promise.all([
        api.getInspectorConfig(),
        api.listInspectorHistory(),
      ]);
      config = cfg;
      visibility = cfg.urlscanVisibility === 'public' ? 'public' : 'unlisted';
      history = hist;
      // Gently expand key setup drawer on first visit when neither cloud key is configured
      if (!cfg.urlscanConfigured && !cfg.virustotalConfigured) {
        showKeyPanel = true;
      }
    } catch (err) {
      appStore.pushToast('warn', `读取查验配置失败：${formatApiError(err)}`);
    }
  }

  async function saveKeys() {
    if (savingKeys) return;
    savingKeys = true;
    try {
      const payload: {
        urlscanApiKey?: string;
        virustotalApiKey?: string;
        urlscanVisibility?: 'unlisted' | 'public';
      } = { urlscanVisibility: visibility };
      if (urlscanInput.trim()) payload.urlscanApiKey = urlscanInput.trim();
      if (vtInput.trim()) payload.virustotalApiKey = vtInput.trim();

      const updated = await api.saveInspectorConfig(payload);
      config = updated;
      urlscanInput = '';
      vtInput = '';
      keyTest = null;
      appStore.pushToast('ok', '云端密钥已用 Windows 原生 DPAPI 加密保存至本机');
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      savingKeys = false;
    }
  }

  async function clearSingleKey(which: 'urlscan' | 'virustotal') {
    if (savingKeys) return;
    savingKeys = true;
    try {
      const updated = await api.saveInspectorConfig(
        which === 'urlscan' ? { urlscanApiKey: '' } : { virustotalApiKey: '' },
      );
      config = updated;
      keyTest = null;
      appStore.pushToast(
        'ok',
        which === 'urlscan' ? '已清除 urlscan.io 本机密钥' : '已清除 VirusTotal 本机密钥',
      );
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      savingKeys = false;
    }
  }

  async function runKeyTest() {
    if (testingKeys) return;
    testingKeys = true;
    keyTest = null;
    try {
      keyTest = await api.testInspectorKeys();
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      testingKeys = false;
    }
  }

  async function openOfficialPage(url: string) {
    if (!appStore.inTauri) return;
    try {
      await api.openInspectorExternalUrl(url);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    }
  }

  async function runUrlCheck() {
    const clean = urlInput.trim();
    if (!clean) {
      appStore.pushToast('warn', '请先粘贴要查验的可疑链接');
      return;
    }
    if (anyBusy || !appStore.inTauri) return;
    urlBusy = true;
    progress = {
      phase: 'start',
      message: '正在离线拆解链接并提交至双云端…（本机绝不访问目标网站）',
      percent: 8,
    };
    try {
      const rep = await api.inspectSuspiciousUrl(clean, forceRescan);
      urlReport = rep;
      history = await api.listInspectorHistory();
    } catch (err) {
      appStore.pushToast('error', `链接查验失败：${formatApiError(err)}`);
    } finally {
      urlBusy = false;
      progress = null;
    }
  }

  async function cancelScan() {
    try {
      await api.cancelInspectorScan();
      appStore.pushToast('info', '正在取消当前云端查验…');
    } catch {
      // ignore
    }
  }

  async function pickLocalFile() {
    if (!appStore.inTauri) return;
    try {
      const picked = await api.pickPathDialog({
        pickFolder: false,
        title: '选择要只读安全查验的文件（绝不运行、默认绝不上传）',
      });
      if (picked) {
        filePath = picked;
        await runFileCheck();
      }
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    }
  }

  async function runFileCheck() {
    const clean = filePath.trim();
    if (!clean) {
      appStore.pushToast('warn', '请先选择或粘贴本地文件路径');
      return;
    }
    if (anyBusy || !appStore.inTauri) return;
    fileBusy = true;
    progress = {
      phase: 'file_start',
      message: '正在只读分析文件头、宏结构与 SHA-256 指纹（绝不运行文件）…',
      percent: 15,
    };
    try {
      const rep = await api.inspectSuspiciousFile(clean, runCloudHash, runDefenderAuto);
      fileReport = rep;
      history = await api.listInspectorHistory();
    } catch (err) {
      appStore.pushToast('error', `文件查验失败：${formatApiError(err)}`);
    } finally {
      fileBusy = false;
      progress = null;
    }
  }

  async function runDefenderOnCurrentFile() {
    if (!fileReport || defenderBusy || !appStore.inTauri) return;
    defenderBusy = true;
    try {
      const def = await api.scanFileDefenderNow(fileReport.filePath);
      const updatedFindings = fileReport.findings.filter((f) => f.source !== 'defender');
      if (def.status === 'threat') {
        updatedFindings.unshift({
          severity: 'danger',
          title: 'Windows 安全中心 (Defender) 检出威胁！',
          detail: def.message,
          source: 'defender',
        });
      } else if (def.status === 'clean') {
        updatedFindings.push({
          severity: 'ok',
          title: 'Windows 安全中心本机扫毒未见威胁',
          detail: def.message,
          source: 'defender',
        });
      }
      const nextVerdict =
        def.status === 'threat'
          ? 'danger'
          : fileReport.verdict === 'unknown' && def.status === 'clean'
            ? 'safe'
            : fileReport.verdict;
      fileReport = {
        ...fileReport,
        defender: def,
        findings: updatedFindings,
        verdict: nextVerdict,
        verdictTitle:
          def.status === 'threat'
            ? '高危文件 · Windows 安全中心已检出威胁！'
            : nextVerdict === 'safe' && fileReport.verdict === 'unknown'
              ? '静态体检与本机扫毒未见异常'
              : fileReport.verdictTitle,
      };
      appStore.pushToast(def.status === 'threat' ? 'error' : 'ok', def.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      defenderBusy = false;
    }
  }

  async function clearAllHistory() {
    if (!appStore.inTauri) return;
    try {
      await api.clearInspectorHistory();
      history = [];
      appStore.pushToast('ok', '已清空查验历史记录');
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    }
  }

  async function copySha256(hash: string) {
    try {
      await navigator.clipboard.writeText(hash);
      copiedHash = true;
      setTimeout(() => (copiedHash = false), 1600);
    } catch {
      // ignore
    }
  }

  function verdictBannerStyle(verdict: string): string {
    switch (verdict) {
      case 'danger':
        return 'border-danger/45 bg-danger/10';
      case 'warn':
        return 'border-warn/45 bg-warn/10';
      case 'safe':
        return 'border-ok/40 bg-ok/10';
      default:
        return 'border-border-strong bg-panel-alt/80';
    }
  }

  function verdictBadgeStyle(verdict: string): string {
    switch (verdict) {
      case 'danger':
        return 'bg-danger text-white';
      case 'warn':
        return 'bg-warn text-white';
      case 'safe':
        return 'bg-ok text-white';
      default:
        return 'bg-border-strong text-ink';
    }
  }

  function verdictShortLabel(verdict: string): string {
    switch (verdict) {
      case 'danger':
        return '高危';
      case 'warn':
        return '警惕';
      case 'safe':
        return '正常';
      default:
        return '初筛';
    }
  }

  function findingBadge(f: InspectorFinding): { label: string; cls: string } {
    switch (f.source) {
      case 'urlscan':
        return { label: 'urlscan.io', cls: 'bg-sky-500/15 text-sky-500' };
      case 'virustotal':
        return { label: 'VirusTotal', cls: 'bg-violet-500/15 text-violet-500' };
      case 'defender':
        return { label: 'Defender', cls: 'bg-emerald-500/15 text-emerald-500' };
      default:
        return { label: '本地规则', cls: 'bg-accent-soft text-accent' };
    }
  }

  function severityDot(sev: string): string {
    if (sev === 'danger') return 'bg-danger';
    if (sev === 'warn') return 'bg-warn';
    if (sev === 'ok') return 'bg-ok';
    return 'bg-accent';
  }

  function vtStatusBadge(vt: VirusTotalCloudReport): { text: string; cls: string } {
    if (vt.status === 'ok') {
      if (vt.malicious > 0) return { text: `${vt.malicious} 家报危`, cls: 'bg-danger/15 text-danger' };
      if (vt.suspicious > 0) return { text: `${vt.suspicious} 家可疑`, cls: 'bg-warn/15 text-warn' };
      return { text: `${vt.totalEngines} 家安全`, cls: 'bg-ok/15 text-ok' };
    }
    if (vt.status === 'not_found') return { text: '未收录', cls: 'bg-panel-alt text-ink-muted' };
    if (vt.status === 'skipped') return { text: '未配置', cls: 'bg-panel-alt text-ink-subtle' };
    return { text: '未完成', cls: 'bg-warn/15 text-warn' };
  }
</script>

<div class="mx-auto max-w-5xl space-y-4">
  <!-- Header Card -->
  <section class="rounded-2xl border border-border bg-panel px-5 py-4 space-y-3.5">
    <div class="flex flex-wrap items-start justify-between gap-3">
      <div class="min-w-0 flex-1 space-y-1">
        <div class="flex flex-wrap items-center gap-2">
          <ScanSearch size={18} class="text-accent shrink-0" />
          <h2 class="text-[16px] font-semibold text-ink">可疑链接与文件云端查验</h2>
          <span class="rounded-full bg-ok/15 px-2.5 py-0.5 text-[10.5px] font-medium text-ok">
            本机零接触 · 防偷 IP
          </span>
        </div>
        <p class="text-[12.5px] leading-relaxed text-ink-subtle">
          全程由 <strong class="font-medium text-ink">urlscan.io</strong> 与
          <strong class="font-medium text-ink">VirusTotal</strong>
          云端替你打开网页、拍实拍截图并用 90+ 杀毒引擎判毒，自动翻译成中文结论；你的电脑绝不访问目标网址，平时 0 后台占用。
        </p>
      </div>

      <button
        type="button"
        onclick={() => (showKeyPanel = !showKeyPanel)}
        class="inline-flex shrink-0 items-center gap-2 rounded-xl border px-3 py-1.5 text-[12px] font-medium transition-colors cursor-pointer {showKeyPanel
          ? 'border-accent bg-accent-soft text-accent'
          : 'border-border bg-panel-alt text-ink hover:border-border-strong'}"
      >
        <KeyRound size={13.5} />
        <span>云端密钥设置</span>
        <span
          class="rounded-full px-1.5 py-0.5 text-[10px] font-semibold leading-none {cloudReadyCount === 2
            ? 'bg-ok/20 text-ok'
            : cloudReadyCount === 1
              ? 'bg-accent/20 text-accent'
              : 'bg-warn/20 text-warn'}"
        >
          {cloudReadyCount === 2 ? '双云端就绪' : cloudReadyCount === 1 ? '已配 1 项' : '待配置'}
        </span>
      </button>
    </div>

    <!-- Mode Tabs -->
    <div class="flex flex-wrap items-center justify-between gap-2 border-t border-border/70 pt-3">
      <div class="inline-flex rounded-xl border border-border bg-surface/70 p-0.5">
        <button
          type="button"
          onclick={() => (subTab = 'url')}
          class="inline-flex items-center gap-1.5 rounded-[10px] px-3.5 py-1.5 text-[12.5px] font-medium transition-all cursor-pointer {subTab === 'url'
            ? 'bg-accent text-accent-ink shadow-xs'
            : 'text-ink-muted hover:text-ink'}"
        >
          <Link2 size={14} />
          <span>可疑链接查验</span>
        </button>
        <button
          type="button"
          onclick={() => (subTab = 'file')}
          class="inline-flex items-center gap-1.5 rounded-[10px] px-3.5 py-1.5 text-[12.5px] font-medium transition-all cursor-pointer {subTab === 'file'
            ? 'bg-accent text-accent-ink shadow-xs'
            : 'text-ink-muted hover:text-ink'}"
        >
          <FileSearch size={14} />
          <span>可疑文件体检</span>
        </button>
      </div>

      <div class="flex items-center gap-2 text-[11.5px] text-ink-subtle">
        <Lock size={12} class="text-ok shrink-0" />
        <span>
          {subTab === 'url'
            ? '已内置本地抓 IP 站识别（webhook.site / grabify / iplogger 等）'
            : '只读静态体检：绝不运行文件、默认绝不上传原件'}
        </span>
      </div>
    </div>
  </section>

  <!-- Collapsible Local API Key Setup Drawer -->
  {#if showKeyPanel}
    <section class="rounded-2xl border border-accent/35 bg-panel p-5 space-y-4">
      <div class="flex flex-wrap items-start justify-between gap-2">
        <div class="space-y-0.5">
          <div class="flex items-center gap-2">
            <KeyRound size={15} class="text-accent" />
            <h3 class="text-[14px] font-semibold text-ink">本机云端查验密钥（免费注册填入）</h3>
            {#if config?.dpapiProtected}
              <span class="rounded-full bg-ok/15 px-2 py-0.5 text-[10px] font-medium text-ok">
                Windows DPAPI 加密存储
              </span>
            {/if}
          </div>
          <p class="text-[12px] text-ink-subtle">
            密钥仅加密保存在你当前 Windows 账户的本地数据库中，配置备份时自动跳过不导出；两个接口各自独立，只填其中一个也能使用。
          </p>
        </div>
        <button
          type="button"
          onclick={() => (showKeyPanel = false)}
          class="rounded-lg p-1 text-ink-subtle hover:bg-panel-alt hover:text-ink cursor-pointer"
          title="收起设置"
        >
          <X size={15} />
        </button>
      </div>

      <div class="grid grid-cols-1 gap-3.5 md:grid-cols-2">
        <!-- urlscan.io card -->
        <div class="rounded-xl border border-border bg-surface/55 p-3.5 space-y-2.5">
          <div class="flex items-center justify-between gap-2">
            <div>
              <div class="flex items-center gap-1.5 text-[13px] font-semibold text-ink">
                <Globe size={14} class="text-sky-500" />
                <span>urlscan.io</span>
                {#if config?.urlscanConfigured}
                  <span class="rounded-full bg-ok/15 px-2 py-0.5 text-[10px] font-medium text-ok">已配置</span>
                {:else}
                  <span class="rounded-full bg-panel-alt px-2 py-0.5 text-[10px] text-ink-subtle">未配置</span>
                {/if}
              </div>
              <p class="text-[11px] text-ink-subtle">云端替你打开网页、拍实拍截图、展开真实跳转（免费 1,000 次/天）</p>
            </div>
          </div>

          {#if config?.urlscanConfigured}
            <div class="flex items-center justify-between rounded-lg border border-border bg-panel px-2.5 py-1.5 text-[11.5px]">
              <span class="font-mono text-ink-muted">当前密钥：{config.urlscanMasked}</span>
              <button
                type="button"
                onclick={() => void clearSingleKey('urlscan')}
                disabled={savingKeys}
                class="text-[11px] text-danger hover:underline cursor-pointer"
              >
                清除
              </button>
            </div>
          {/if}

          <input
            type="password"
            bind:value={urlscanInput}
            placeholder={config?.urlscanConfigured ? '如需更换，粘贴新的 urlscan.io API Key…' : '粘贴你的免费 urlscan.io API Key…'}
            autocomplete="off"
            class="w-full rounded-lg border border-border bg-panel px-3 py-1.5 font-mono text-[12px] text-ink outline-none focus:border-accent"
          />

          <div class="flex flex-wrap items-center justify-between gap-2 pt-0.5">
            <label class="flex items-center gap-1.5 text-[11.5px] text-ink-muted">
              <span>扫描可见性：</span>
              <select
                bind:value={visibility}
                class="rounded-md border border-border bg-panel px-2 py-0.5 text-[11.5px] text-ink outline-none"
              >
                <option value="unlisted">不公开列表 (推荐)</option>
                <option value="public">公开扫描</option>
              </select>
            </label>

            <button
              type="button"
              onclick={() => void openOfficialPage('https://urlscan.io/user/profile/')}
              class="inline-flex items-center gap-1 text-[11.5px] font-medium text-accent hover:underline cursor-pointer"
            >
              <span>免费获取 Key</span>
              <ExternalLink size={11.5} />
            </button>
          </div>

          {#if keyTest}
            <div class="text-[11.5px] {keyTest.urlscanOk === true ? 'text-ok' : keyTest.urlscanOk === false ? 'text-danger' : 'text-ink-subtle'}">
              {keyTest.urlscanMessage}
            </div>
          {/if}
        </div>

        <!-- VirusTotal card -->
        <div class="rounded-xl border border-border bg-surface/55 p-3.5 space-y-2.5">
          <div class="flex items-center justify-between gap-2">
            <div>
              <div class="flex items-center gap-1.5 text-[13px] font-semibold text-ink">
                <Shield size={14} class="text-violet-500" />
                <span>VirusTotal</span>
                {#if config?.virustotalConfigured}
                  <span class="rounded-full bg-ok/15 px-2 py-0.5 text-[10px] font-medium text-ok">已配置</span>
                {:else}
                  <span class="rounded-full bg-panel-alt px-2 py-0.5 text-[10px] text-ink-subtle">未配置</span>
                {/if}
              </div>
              <p class="text-[11px] text-ink-subtle">全球 90+ 杀毒/反钓鱼引擎投票 + 文件 SHA-256 指纹查毒（免费 500 次/天）</p>
            </div>
          </div>

          {#if config?.virustotalConfigured}
            <div class="flex items-center justify-between rounded-lg border border-border bg-panel px-2.5 py-1.5 text-[11.5px]">
              <span class="font-mono text-ink-muted">当前密钥：{config.virustotalMasked}</span>
              <button
                type="button"
                onclick={() => void clearSingleKey('virustotal')}
                disabled={savingKeys}
                class="text-[11px] text-danger hover:underline cursor-pointer"
              >
                清除
              </button>
            </div>
          {/if}

          <input
            type="password"
            bind:value={vtInput}
            placeholder={config?.virustotalConfigured ? '如需更换，粘贴新的 VirusTotal API Key…' : '粘贴你的免费 VirusTotal API Key…'}
            autocomplete="off"
            class="w-full rounded-lg border border-border bg-panel px-3 py-1.5 font-mono text-[12px] text-ink outline-none focus:border-accent"
          />

          <div class="flex flex-wrap items-center justify-between gap-2 pt-0.5">
            <span class="text-[11px] text-ink-subtle">文件查毒仅发送哈希，绝不上传原件</span>
            <button
              type="button"
              onclick={() => void openOfficialPage('https://www.virustotal.com/gui/my-apikey')}
              class="inline-flex items-center gap-1 text-[11.5px] font-medium text-accent hover:underline cursor-pointer"
            >
              <span>免费获取 Key</span>
              <ExternalLink size={11.5} />
            </button>
          </div>

          {#if keyTest}
            <div class="text-[11.5px] {keyTest.virustotalOk === true ? 'text-ok' : keyTest.virustotalOk === false ? 'text-danger' : 'text-ink-subtle'}">
              {keyTest.virustotalMessage}
            </div>
          {/if}
        </div>
      </div>

      <div class="flex flex-wrap items-center justify-between gap-2 border-t border-border/70 pt-3">
        <span class="text-[11.5px] text-ink-subtle">
          提示：两个网站注册后在个人设置里复制 API Key 即可免费使用；联网将自动遵循你当前的系统代理设置。
        </span>
        <div class="flex items-center gap-2">
          <button
            type="button"
            onclick={() => void runKeyTest()}
            disabled={testingKeys || savingKeys || !appStore.inTauri}
            class="inline-flex items-center gap-1.5 rounded-lg border border-border bg-panel-alt px-3 py-1.5 text-[12px] font-medium text-ink hover:border-accent/50 disabled:opacity-50 cursor-pointer"
          >
            <RefreshCw size={13} class={testingKeys ? 'animate-spin' : ''} />
            <span>{testingKeys ? '测试中…' : '测试连通性'}</span>
          </button>
          <button
            type="button"
            onclick={() => void saveKeys()}
            disabled={savingKeys || !appStore.inTauri}
            class="inline-flex items-center gap-1.5 rounded-lg bg-accent px-4 py-1.5 text-[12px] font-medium text-accent-ink disabled:opacity-50 cursor-pointer"
          >
            <Check size={13.5} />
            <span>{savingKeys ? '保存中…' : '保存密钥'}</span>
          </button>
        </div>
      </div>
    </section>
  {/if}

  <!-- Progress Banner -->
  {#if anyBusy && progress}
    <section class="rounded-2xl border border-accent/35 bg-accent-soft/80 px-5 py-3.5 space-y-2">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex items-center gap-2 text-[12.5px] font-medium text-accent">
          <Loader2 size={15} class="animate-spin shrink-0" />
          <span>{progress.message}</span>
        </div>
        {#if urlBusy}
          <button
            type="button"
            onclick={() => void cancelScan()}
            class="rounded-lg border border-accent/40 bg-panel px-2.5 py-1 text-[11.5px] font-medium text-ink hover:border-danger hover:text-danger cursor-pointer"
          >
            取消查验
          </button>
        {/if}
      </div>
      <div class="h-1.5 w-full overflow-hidden rounded-full bg-panel/80">
        <div
          class="h-full rounded-full bg-accent transition-all duration-500"
          style="width: {Math.max(10, Math.min(100, progress.percent))}%;"
        ></div>
      </div>
    </section>
  {/if}

  <!-- ==================== TAB 1: SUSPICIOUS URL CHECK ==================== -->
  {#if subTab === 'url'}
    <section class="rounded-2xl border border-border bg-panel p-5 space-y-3">
      <div class="flex flex-wrap gap-2">
        <input
          type="text"
          bind:value={urlInput}
          onkeydown={(e) => {
            if (e.key === 'Enter') void runUrlCheck();
          }}
          placeholder="把别人发来的可疑链接粘贴到这里（例如 https://...），放心粘贴，本机绝不会去访问它"
          class="min-w-64 flex-1 rounded-xl border border-border bg-surface px-3.5 py-2.5 font-mono text-[12.5px] text-ink outline-none focus:border-accent"
        />
        <button
          type="button"
          onclick={() => void runUrlCheck()}
          disabled={anyBusy || !appStore.inTauri}
          class="inline-flex items-center gap-1.5 rounded-xl bg-accent px-5 py-2.5 text-[13px] font-semibold text-accent-ink shadow-xs disabled:opacity-50 cursor-pointer"
        >
          {#if urlBusy}
            <Loader2 size={15} class="animate-spin" />
            <span>云端查验中…</span>
          {:else}
            <ScanSearch size={15} />
            <span>开始云端查验</span>
          {/if}
        </button>
      </div>

      <div class="flex flex-wrap items-center justify-between gap-2 text-[11.5px] text-ink-subtle">
        <span>
          安全提示：请勿提交包含你个人私密密码、网盘私密链接或公司内部 Token 的网址至云端扫描。
        </span>
        <label class="inline-flex items-center gap-1.5 text-ink-muted cursor-pointer">
          <input type="checkbox" bind:checked={forceRescan} class="h-3.5 w-3.5 accent-accent cursor-pointer" />
          <span>跳过 VirusTotal 缓存强制重扫</span>
        </label>
      </div>
    </section>

    {#if urlReport}
      <!-- Verdict Hero Banner -->
      <section class="rounded-2xl border p-5 space-y-3 {verdictBannerStyle(urlReport.verdict)}">
        <div class="flex flex-wrap items-start justify-between gap-3">
          <div class="flex items-start gap-3">
            <div class="mt-0.5 shrink-0">
              {#if urlReport.verdict === 'danger'}
                <ShieldAlert size={24} class="text-danger" />
              {:else if urlReport.verdict === 'warn'}
                <AlertTriangle size={24} class="text-warn" />
              {:else if urlReport.verdict === 'safe'}
                <CheckCircle2 size={24} class="text-ok" />
              {:else}
                <Shield size={24} class="text-ink-muted" />
              {/if}
            </div>
            <div class="space-y-1">
              <div class="flex flex-wrap items-center gap-2">
                <span class="rounded-full px-2.5 py-0.5 text-[11px] font-semibold {verdictBadgeStyle(urlReport.verdict)}">
                  {verdictShortLabel(urlReport.verdict)}
                </span>
                <h3 class="text-[15.5px] font-bold text-ink">{urlReport.verdictTitle}</h3>
              </div>
              <p class="text-[13px] text-ink">{urlReport.verdictSummary}</p>
              <p class="text-[12px] text-ink-muted">建议：{urlReport.adviceZh}</p>
            </div>
          </div>

          <div class="shrink-0 text-right text-[11px] text-ink-subtle font-mono">
            <div>{urlReport.checkedAt}</div>
            <div>耗时 {(urlReport.elapsedMs / 1000).toFixed(1)} 秒</div>
          </div>
        </div>

        <div class="rounded-xl border border-border/70 bg-panel/75 px-3.5 py-2 font-mono text-[11.5px] text-ink-muted break-all">
          待查网址：{urlReport.offline.normalizedUrl || urlReport.offline.rawInput}
        </div>
      </section>

      <!-- Combined Plain-Chinese Findings -->
      {#if urlReport.combinedFindings.length > 0}
        <section class="rounded-2xl border border-border bg-panel p-4 space-y-2.5">
          <h4 class="text-[13.5px] font-semibold text-ink">逐项安全研判明细</h4>
          <div class="space-y-2">
            {#each urlReport.combinedFindings as f}
              {@const src = findingBadge(f)}
              <div class="flex items-start gap-2.5 rounded-xl border border-border/70 bg-surface/55 px-3.5 py-2.5">
                <span class="mt-1.5 h-2 w-2 shrink-0 rounded-full {severityDot(f.severity)}"></span>
                <div class="min-w-0 flex-1 space-y-0.5">
                  <div class="flex flex-wrap items-center gap-2">
                    <span class="text-[12.5px] font-semibold text-ink">{f.title}</span>
                    <span class="rounded-full px-2 py-0.5 text-[10px] font-medium {src.cls}">
                      {src.label}
                    </span>
                  </div>
                  <p class="text-[12px] leading-relaxed text-ink-muted">{f.detail}</p>
                </div>
              </div>
            {/each}
          </div>
        </section>
      {/if}

      <!-- Dual Cloud Details: Left urlscan.io + Screenshot, Right VirusTotal -->
      <div class="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <!-- urlscan.io Card -->
        <section class="rounded-2xl border border-border bg-panel p-4 space-y-3 flex flex-col">
          <div class="flex items-center justify-between gap-2">
            <div class="flex items-center gap-2">
              <Globe size={16} class="text-sky-500" />
              <h4 class="text-[14px] font-semibold text-ink">urlscan.io 云端实拍与解析</h4>
            </div>
            <span
              class="rounded-full px-2 py-0.5 text-[10.5px] font-medium {urlReport.urlscan.status === 'ok'
                ? urlReport.urlscan.malicious
                  ? 'bg-danger/15 text-danger'
                  : 'bg-ok/15 text-ok'
                : 'bg-panel-alt text-ink-subtle'}"
            >
              {urlReport.urlscan.status === 'ok'
                ? urlReport.urlscan.malicious
                  ? '云端判危'
                  : '实测完成'
                : urlReport.urlscan.status === 'skipped'
                  ? '未启用'
                  : '未完成'}
            </span>
          </div>

          {#if urlReport.urlscan.status === 'ok'}
            {#if urlReport.urlscan.screenshotDataUrl}
              <div class="group relative overflow-hidden rounded-xl border border-border bg-surface">
                <img
                  src={urlReport.urlscan.screenshotDataUrl}
                  alt="urlscan.io 云端网页实拍截图"
                  class="max-h-64 w-full object-contain bg-black/5"
                />
                <button
                  type="button"
                  onclick={() => (screenshotModal = true)}
                  class="absolute right-2.5 bottom-2.5 inline-flex items-center gap-1 rounded-lg bg-black/70 px-2.5 py-1 text-[11px] font-medium text-white opacity-90 hover:opacity-100 cursor-pointer"
                >
                  <Maximize2 size={12} />
                  <span>查看大图</span>
                </button>
              </div>
            {:else}
              <div class="rounded-xl border border-dashed border-border bg-surface/50 px-3 py-6 text-center text-[12px] text-ink-subtle">
                云端未能生成页面截图（可能是接口页、空白页或链接已失效）
              </div>
            {/if}

            <div class="grid grid-cols-2 gap-2 text-[12px]">
              <div class="rounded-lg border border-border/70 bg-surface/55 px-3 py-2">
                <div class="text-[10.5px] text-ink-subtle">最终落地域名</div>
                <div class="truncate font-mono font-medium text-ink" title={urlReport.urlscan.finalDomain ?? ''}>
                  {urlReport.urlscan.finalDomain ?? '—'}
                </div>
              </div>
              <div class="rounded-lg border border-border/70 bg-surface/55 px-3 py-2">
                <div class="text-[10.5px] text-ink-subtle">服务器归属地</div>
                <div class="truncate font-medium text-ink">
                  {urlReport.urlscan.serverCountryZh ?? '未知'}
                  {#if urlReport.urlscan.serverCity}· {urlReport.urlscan.serverCity}{/if}
                </div>
              </div>
              <div class="rounded-lg border border-border/70 bg-surface/55 px-3 py-2">
                <div class="text-[10.5px] text-ink-subtle">机房 / 运营商</div>
                <div class="truncate text-ink" title={urlReport.urlscan.asnName ?? ''}>
                  {urlReport.urlscan.asnName ?? '—'}
                </div>
              </div>
              <div class="rounded-lg border border-border/70 bg-surface/55 px-3 py-2">
                <div class="text-[10.5px] text-ink-subtle">请求规模</div>
                <div class="font-mono text-ink">
                  {urlReport.urlscan.requestsCount} 次请求 · {urlReport.urlscan.uniqueIps} 个 IP
                </div>
              </div>
            </div>

            {#if urlReport.urlscan.pageTitle}
              <div class="rounded-lg border border-border/70 bg-surface/55 px-3 py-2 text-[12px]">
                <span class="text-ink-subtle">网页标题：</span>
                <span class="text-ink">{urlReport.urlscan.pageTitle}</span>
              </div>
            {/if}

            {#if urlReport.urlscan.redirectChain.length > 1}
              <div class="rounded-lg border border-border/70 bg-surface/55 px-3 py-2 space-y-1 text-[11.5px]">
                <div class="font-medium text-ink-muted">真实跳转路径（共 {urlReport.urlscan.redirectChain.length} 步）</div>
                {#each urlReport.urlscan.redirectChain as hop, idx}
                  <div class="truncate font-mono text-[11px] text-ink-subtle" title={hop}>
                    {idx + 1}. {hop}
                  </div>
                {/each}
              </div>
            {/if}
          {:else}
            <div class="flex-1 rounded-xl border border-dashed border-border bg-surface/45 p-4 text-[12.5px] text-ink-muted flex flex-col justify-center gap-2">
              <p>{urlReport.urlscan.message}</p>
              {#if urlReport.urlscan.status === 'skipped' && !config?.urlscanConfigured}
                <div>
                  <button
                    type="button"
                    onclick={() => (showKeyPanel = true)}
                    class="rounded-lg bg-accent/15 px-3 py-1 text-[12px] font-medium text-accent hover:bg-accent hover:text-white cursor-pointer"
                  >
                    填入免费 urlscan.io 密钥 →
                  </button>
                </div>
              {/if}
            </div>
          {/if}

          {#if urlReport.urlscan.reportUrl}
            <div class="pt-1">
              <button
                type="button"
                onclick={() => urlReport?.urlscan.reportUrl && void openOfficialPage(urlReport.urlscan.reportUrl)}
                class="inline-flex items-center gap-1.5 text-[12px] font-medium text-accent hover:underline cursor-pointer"
              >
                <span>在 urlscan.io 查看原始报告</span>
                <ExternalLink size={12.5} />
              </button>
            </div>
          {/if}
        </section>

        <!-- VirusTotal Card -->
        <section class="rounded-2xl border border-border bg-panel p-4 space-y-3 flex flex-col">
          <div class="flex items-center justify-between gap-2">
            <div class="flex items-center gap-2">
              <ShieldCheck size={16} class="text-violet-500" />
              <h4 class="text-[14px] font-semibold text-ink">VirusTotal 全球安全引擎投票</h4>
            </div>
            {#if urlVtBadge}
              <span class="rounded-full px-2 py-0.5 text-[10.5px] font-medium {urlVtBadge.cls}">
                {urlVtBadge.text}
              </span>
            {/if}
          </div>

          {#if urlReport.virustotal.status === 'ok'}
            <div class="grid grid-cols-4 gap-2 text-center">
              <div class="rounded-xl border border-border/70 bg-surface/60 py-2.5">
                <div class="font-mono text-[18px] font-bold {urlReport.virustotal.malicious > 0 ? 'text-danger' : 'text-ink'}">
                  {urlReport.virustotal.malicious}
                </div>
                <div class="text-[11px] text-ink-subtle">恶意</div>
              </div>
              <div class="rounded-xl border border-border/70 bg-surface/60 py-2.5">
                <div class="font-mono text-[18px] font-bold {urlReport.virustotal.suspicious > 0 ? 'text-warn' : 'text-ink'}">
                  {urlReport.virustotal.suspicious}
                </div>
                <div class="text-[11px] text-ink-subtle">可疑</div>
              </div>
              <div class="rounded-xl border border-border/70 bg-surface/60 py-2.5">
                <div class="font-mono text-[18px] font-bold text-ok">
                  {urlReport.virustotal.harmless}
                </div>
                <div class="text-[11px] text-ink-subtle">安全</div>
              </div>
              <div class="rounded-xl border border-border/70 bg-surface/60 py-2.5">
                <div class="font-mono text-[18px] font-bold text-ink-muted">
                  {urlReport.virustotal.undetected}
                </div>
                <div class="text-[11px] text-ink-subtle">未检出</div>
              </div>
            </div>

            <p class="text-[12px] text-ink-muted">
              {urlReport.virustotal.summaryZh}
              {#if urlReport.virustotal.lastAnalysisDate}
                <span class="text-ink-subtle">（最近分析：{urlReport.virustotal.lastAnalysisDate}）</span>
              {/if}
            </p>

            {#if urlReport.virustotal.flaggedEngines.length > 0}
              <div class="rounded-xl border border-danger/30 bg-danger/5 p-3 space-y-1.5">
                <div class="text-[11.5px] font-semibold text-danger">报警安全厂商清单</div>
                <div class="max-h-44 space-y-1 overflow-y-auto pr-1">
                  {#each urlReport.virustotal.flaggedEngines as hit}
                    <div class="flex items-center justify-between gap-2 text-[11.5px]">
                      <span class="truncate font-medium text-ink">{hit.engine}</span>
                      <span class="shrink-0 rounded-full px-2 py-0.5 text-[10.5px] {hit.category === 'malicious' ? 'bg-danger/15 text-danger' : 'bg-warn/15 text-warn'}">
                        {hit.resultZh}
                      </span>
                    </div>
                  {/each}
                </div>
              </div>
            {:else}
              <div class="rounded-xl border border-ok/25 bg-ok/5 px-3.5 py-3 text-[12px] text-ok">
                无任何安全厂商对该网址标记恶意或钓鱼。
              </div>
            {/if}
          {:else}
            <div class="flex-1 rounded-xl border border-dashed border-border bg-surface/45 p-4 text-[12.5px] text-ink-muted flex flex-col justify-center gap-2">
              <p>{urlReport.virustotal.message}</p>
              {#if urlReport.virustotal.status === 'skipped' && !config?.virustotalConfigured}
                <div>
                  <button
                    type="button"
                    onclick={() => (showKeyPanel = true)}
                    class="rounded-lg bg-accent/15 px-3 py-1 text-[12px] font-medium text-accent hover:bg-accent hover:text-white cursor-pointer"
                  >
                    填入免费 VirusTotal 密钥 →
                  </button>
                </div>
              {/if}
            </div>
          {/if}

          {#if urlReport.virustotal.reportUrl}
            <div class="mt-auto pt-1">
              <button
                type="button"
                onclick={() => urlReport?.virustotal.reportUrl && void openOfficialPage(urlReport.virustotal.reportUrl)}
                class="inline-flex items-center gap-1.5 text-[12px] font-medium text-accent hover:underline cursor-pointer"
              >
                <span>在 VirusTotal 查看完整报告</span>
                <ExternalLink size={12.5} />
              </button>
            </div>
          {/if}
        </section>
      </div>
    {/if}
  {/if}

  <!-- ==================== TAB 2: SUSPICIOUS FILE CHECK ==================== -->
  {#if subTab === 'file'}
    <section class="rounded-2xl border border-border bg-panel p-5 space-y-3.5">
      <div class="flex flex-wrap gap-2">
        <input
          type="text"
          bind:value={filePath}
          onkeydown={(e) => {
            if (e.key === 'Enter') void runFileCheck();
          }}
          placeholder="选择或粘贴本地可疑文件路径（如 PDF / Word / 压缩包 / 安装包），绝不运行也不会上传原件"
          class="min-w-64 flex-1 rounded-xl border border-border bg-surface px-3.5 py-2.5 font-mono text-[12px] text-ink outline-none focus:border-accent"
        />
        <button
          type="button"
          onclick={() => void pickLocalFile()}
          disabled={anyBusy || !appStore.inTauri}
          class="inline-flex items-center gap-1.5 rounded-xl border border-border bg-panel-alt px-3.5 py-2.5 text-[12.5px] font-medium text-ink hover:border-accent disabled:opacity-50 cursor-pointer"
        >
          <FolderOpen size={15} />
          <span>选择文件…</span>
        </button>
        <button
          type="button"
          onclick={() => void runFileCheck()}
          disabled={anyBusy || !appStore.inTauri}
          class="inline-flex items-center gap-1.5 rounded-xl bg-accent px-5 py-2.5 text-[13px] font-semibold text-accent-ink shadow-xs disabled:opacity-50 cursor-pointer"
        >
          {#if fileBusy}
            <Loader2 size={15} class="animate-spin" />
            <span>体检中…</span>
          {:else}
            <FileSearch size={15} />
            <span>开始安全体检</span>
          {/if}
        </button>
      </div>

      <div class="flex flex-wrap items-center gap-5 text-[12px] text-ink-muted">
        <label class="inline-flex items-center gap-1.5 cursor-pointer">
          <input type="checkbox" bind:checked={runCloudHash} class="h-3.5 w-3.5 accent-accent cursor-pointer" />
          <span>仅发送 SHA-256 指纹查 VirusTotal 杀毒库（不上传原件）</span>
        </label>
        <label class="inline-flex items-center gap-1.5 cursor-pointer">
          <input type="checkbox" bind:checked={runDefenderAuto} class="h-3.5 w-3.5 accent-accent cursor-pointer" />
          <span>同时调用本机 Windows 安全中心 (Defender) 扫毒</span>
        </label>
      </div>
    </section>

    {#if fileReport}
      <!-- File Verdict Hero -->
      <section class="rounded-2xl border p-5 space-y-3 {verdictBannerStyle(fileReport.verdict)}">
        <div class="flex flex-wrap items-start justify-between gap-3">
          <div class="flex items-start gap-3">
            <div class="mt-0.5 shrink-0">
              {#if fileReport.verdict === 'danger'}
                <ShieldAlert size={24} class="text-danger" />
              {:else if fileReport.verdict === 'warn'}
                <AlertTriangle size={24} class="text-warn" />
              {:else if fileReport.verdict === 'safe'}
                <CheckCircle2 size={24} class="text-ok" />
              {:else}
                <Shield size={24} class="text-ink-muted" />
              {/if}
            </div>
            <div class="space-y-1">
              <div class="flex flex-wrap items-center gap-2">
                <span class="rounded-full px-2.5 py-0.5 text-[11px] font-semibold {verdictBadgeStyle(fileReport.verdict)}">
                  {verdictShortLabel(fileReport.verdict)}
                </span>
                <h3 class="text-[15.5px] font-bold text-ink">{fileReport.verdictTitle}</h3>
              </div>
              <p class="text-[13px] text-ink">{fileReport.verdictSummary}</p>
              <p class="text-[12px] text-ink-muted">建议：{fileReport.adviceZh}</p>
            </div>
          </div>

          <button
            type="button"
            onclick={() => void runDefenderOnCurrentFile()}
            disabled={defenderBusy || anyBusy}
            class="inline-flex shrink-0 items-center gap-1.5 rounded-xl border border-border bg-panel px-3.5 py-2 text-[12px] font-medium text-ink hover:border-accent disabled:opacity-50 cursor-pointer"
          >
            <ShieldCheck size={14} class={defenderBusy ? 'animate-pulse text-accent' : 'text-ok'} />
            <span>{defenderBusy ? 'Defender 扫毒中…' : '用 Windows 安全中心扫毒'}</span>
          </button>
        </div>

        <!-- File Identity Grid -->
        <div class="grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-4 text-[12px]">
          <div class="rounded-xl border border-border/70 bg-panel/80 px-3 py-2">
            <div class="text-[10.5px] text-ink-subtle">文件名与大小</div>
            <div class="truncate font-medium text-ink" title={fileReport.fileName}>{fileReport.fileName}</div>
            <div class="font-mono text-[11px] text-ink-subtle">{formatBytes(fileReport.sizeBytes)}</div>
          </div>
          <div class="rounded-xl border border-border/70 bg-panel/80 px-3 py-2">
            <div class="text-[10.5px] text-ink-subtle">真实格式识别（文件头）</div>
            <div class="truncate font-medium text-ink">{fileReport.detectedMagicZh}</div>
            <div class="font-mono text-[11px] text-ink-subtle">声称后缀：{fileReport.extension || '无'}</div>
          </div>
          <div class="rounded-xl border border-border/70 bg-panel/80 px-3 py-2">
            <div class="text-[10.5px] text-ink-subtle">下载来源标记 (MOTW)</div>
            <div class="truncate font-medium text-ink">{fileReport.motw.zoneLabelZh}</div>
            {#if fileReport.motw.hostUrl}
              <div class="truncate font-mono text-[10.5px] text-ink-subtle" title={fileReport.motw.hostUrl}>
                {fileReport.motw.hostUrl}
              </div>
            {/if}
          </div>
          <div class="rounded-xl border border-border/70 bg-panel/80 px-3 py-2">
            <div class="text-[10.5px] text-ink-subtle">数字签名状态</div>
            <div class="truncate font-medium text-ink">
              {fileReport.signature.checked
                ? fileReport.signature.valid
                  ? fileReport.signature.publisher || '签名有效'
                  : fileReport.signature.statusZh
                : '非程序类文件（无需代码签名）'}
            </div>
            {#if fileReport.signature.notAfter}
              <div class="text-[10.5px] text-ink-subtle">有效期至 {fileReport.signature.notAfter}</div>
            {/if}
          </div>
        </div>

        <!-- SHA-256 Bar -->
        <div class="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-border/70 bg-panel/80 px-3.5 py-2 text-[11.5px]">
          <div class="min-w-0 flex-1 truncate font-mono text-ink-muted" title={fileReport.sha256}>
            SHA-256 指纹：{fileReport.sha256}
          </div>
          <button
            type="button"
            onclick={() => fileReport && void copySha256(fileReport.sha256)}
            class="inline-flex shrink-0 items-center gap-1 rounded-md border border-border bg-panel-alt px-2 py-0.5 text-[11px] text-ink-muted hover:text-ink cursor-pointer"
          >
            {#if copiedHash}
              <Check size={11.5} class="text-ok" />
              <span>已复制</span>
            {:else}
              <Copy size={11.5} />
              <span>复制指纹</span>
            {/if}
          </button>
        </div>
      </section>

      <!-- File Findings + VT Hash Card -->
      <div class="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <section class="rounded-2xl border border-border bg-panel p-4 space-y-2.5">
          <div class="flex items-center justify-between">
            <h4 class="text-[13.5px] font-semibold text-ink">本地只读体检明细</h4>
            {#if fileReport.zipEntriesChecked > 0}
              <span class="text-[11px] text-ink-subtle">已透视包内 {fileReport.zipEntriesChecked} 个条目</span>
            {/if}
          </div>

          {#if fileReport.findings.length === 0}
            <div class="rounded-xl border border-ok/25 bg-ok/5 px-3.5 py-3 text-[12px] text-ok">
              未发现假后缀伪装、方向反转字符、VBA 宏、隐藏恶意脚本或偷 IP 暗链。
            </div>
          {:else}
            <div class="space-y-2">
              {#each fileReport.findings as f}
                {@const src = findingBadge(f)}
                <div class="flex items-start gap-2.5 rounded-xl border border-border/70 bg-surface/55 px-3 py-2.5">
                  <span class="mt-1.5 h-2 w-2 shrink-0 rounded-full {severityDot(f.severity)}"></span>
                  <div class="min-w-0 flex-1 space-y-0.5">
                    <div class="flex flex-wrap items-center gap-1.5">
                      <span class="text-[12.5px] font-semibold text-ink">{f.title}</span>
                      <span class="rounded-full px-2 py-0.5 text-[10px] font-medium {src.cls}">{src.label}</span>
                    </div>
                    <p class="text-[12px] leading-relaxed text-ink-muted">{f.detail}</p>
                  </div>
                </div>
              {/each}
            </div>
          {/if}

          {#if fileReport.extractedUrls.length > 0}
            <div class="rounded-xl border border-border/70 bg-surface/50 p-3 space-y-1.5">
              <div class="text-[11.5px] font-medium text-ink-muted">
                从文件内部静态提取到的外链（点击可送去「链接查验」）：
              </div>
              <div class="max-h-32 space-y-1 overflow-y-auto">
                {#each fileReport.extractedUrls as u}
                  <button
                    type="button"
                    onclick={() => {
                      urlInput = u;
                      subTab = 'url';
                    }}
                    class="block w-full truncate text-left font-mono text-[11px] text-accent hover:underline cursor-pointer"
                    title="填入链接查验"
                  >
                    {u}
                  </button>
                {/each}
              </div>
            </div>
          {/if}
        </section>

        <!-- File VT Hash & Defender Summary Card -->
        <section class="rounded-2xl border border-border bg-panel p-4 space-y-3">
          <div class="flex items-center justify-between gap-2">
            <div class="flex items-center gap-2">
              <ShieldCheck size={16} class="text-violet-500" />
              <h4 class="text-[14px] font-semibold text-ink">VirusTotal 指纹查毒（零上传）</h4>
            </div>
            {#if fileVtBadge}
              <span class="rounded-full px-2 py-0.5 text-[10.5px] font-medium {fileVtBadge.cls}">
                {fileVtBadge.text}
              </span>
            {/if}
          </div>

          {#if fileReport.virustotal.status === 'ok'}
            <div class="grid grid-cols-3 gap-2 text-center">
              <div class="rounded-xl border border-border/70 bg-surface/60 py-2">
                <div class="font-mono text-[17px] font-bold {fileReport.virustotal.malicious > 0 ? 'text-danger' : 'text-ink'}">
                  {fileReport.virustotal.malicious}
                </div>
                <div class="text-[11px] text-ink-subtle">报毒</div>
              </div>
              <div class="rounded-xl border border-border/70 bg-surface/60 py-2">
                <div class="font-mono text-[17px] font-bold {fileReport.virustotal.suspicious > 0 ? 'text-warn' : 'text-ink'}">
                  {fileReport.virustotal.suspicious}
                </div>
                <div class="text-[11px] text-ink-subtle">可疑</div>
              </div>
              <div class="rounded-xl border border-border/70 bg-surface/60 py-2">
                <div class="font-mono text-[17px] font-bold text-ok">
                  {fileReport.virustotal.totalEngines}
                </div>
                <div class="text-[11px] text-ink-subtle">总引擎</div>
              </div>
            </div>
            <p class="text-[12px] text-ink-muted">{fileReport.virustotal.summaryZh}</p>
            {#if fileReport.virustotal.threatLabel}
              <div class="rounded-lg bg-danger/10 px-3 py-1.5 text-[12px] font-medium text-danger">
                主流病毒家族归类：{fileReport.virustotal.threatLabel}
              </div>
            {/if}
            {#if fileReport.virustotal.reportUrl}
              <button
                type="button"
                onclick={() => fileReport?.virustotal.reportUrl && void openOfficialPage(fileReport.virustotal.reportUrl)}
                class="inline-flex items-center gap-1.5 text-[12px] font-medium text-accent hover:underline cursor-pointer"
              >
                <span>在 VirusTotal 查看该指纹报告</span>
                <ExternalLink size={12.5} />
              </button>
            {/if}
          {:else}
            <div class="rounded-xl border border-dashed border-border bg-surface/45 p-3.5 text-[12px] text-ink-muted">
              {fileReport.virustotal.message}
            </div>
          {/if}

          <div class="border-t border-border/70 pt-3 space-y-1.5">
            <div class="flex items-center justify-between text-[12.5px]">
              <span class="font-semibold text-ink">本机 Windows 安全中心 (Defender)</span>
              <span class="text-[11px] {fileReport.defender.status === 'clean' ? 'text-ok' : fileReport.defender.status === 'threat' ? 'text-danger font-semibold' : 'text-ink-subtle'}">
                {fileReport.defender.status === 'clean'
                  ? '未见威胁'
                  : fileReport.defender.status === 'threat'
                    ? '检出威胁'
                    : fileReport.defender.status === 'skipped'
                      ? '尚未扫描'
                      : '状态异常'}
              </span>
            </div>
            <p class="text-[12px] text-ink-subtle">{fileReport.defender.message}</p>
          </div>
        </section>
      </div>
    {/if}
  {/if}

  <!-- Recent Check History -->
  {#if history.length > 0}
    <section class="rounded-2xl border border-border bg-panel p-4 space-y-2.5">
      <div class="flex items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <History size={15} class="text-ink-muted" />
          <h4 class="text-[13.5px] font-semibold text-ink">最近查验记录（仅保存在本机）</h4>
          <span class="text-[11px] text-ink-subtle">共 {history.length} 条</span>
        </div>
        <button
          type="button"
          onclick={() => void clearAllHistory()}
          class="inline-flex items-center gap-1 rounded-lg px-2 py-1 text-[11.5px] text-ink-subtle hover:bg-danger/10 hover:text-danger cursor-pointer"
        >
          <Trash2 size={12} />
          <span>清空记录</span>
        </button>
      </div>

      <div class="divide-y divide-border/70 rounded-xl border border-border/70">
        {#each history.slice(0, 10) as item (item.id)}
          <div class="flex flex-wrap items-center justify-between gap-2 px-3.5 py-2 text-[12px] hover:bg-panel-alt/50">
            <div class="flex min-w-0 flex-1 items-center gap-2">
              <span class="shrink-0 rounded-full px-2 py-0.5 text-[10px] font-semibold {verdictBadgeStyle(item.verdict)}">
                {verdictShortLabel(item.verdict)}
              </span>
              <span class="shrink-0 rounded bg-surface px-1.5 py-0.5 text-[10px] text-ink-subtle">
                {item.kind === 'url' ? '链接' : '文件'}
              </span>
              <button
                type="button"
                onclick={() => {
                  if (item.kind === 'url') {
                    subTab = 'url';
                    urlInput = item.target;
                  }
                }}
                class="min-w-0 truncate text-left font-mono text-ink hover:text-accent cursor-pointer"
                title={item.target}
              >
                {item.target}
              </button>
            </div>
            <div class="flex shrink-0 items-center gap-2.5 text-[11px] text-ink-subtle">
              {#if item.vtTotal > 0}
                <span class="font-mono {item.vtMalicious > 0 ? 'text-danger font-semibold' : 'text-ok'}">
                  VT {item.vtMalicious}/{item.vtTotal}
                </span>
              {/if}
              {#if item.urlscanReportUrl}
                <button
                  type="button"
                  onclick={() => item.urlscanReportUrl && void openOfficialPage(item.urlscanReportUrl)}
                  class="text-accent hover:underline cursor-pointer"
                >
                  urlscan
                </button>
              {/if}
              {#if item.vtReportUrl}
                <button
                  type="button"
                  onclick={() => item.vtReportUrl && void openOfficialPage(item.vtReportUrl)}
                  class="text-accent hover:underline cursor-pointer"
                >
                  VT
                </button>
              {/if}
              <span class="hidden font-mono sm:inline">{item.checkedAt.slice(5, 16)}</span>
            </div>
          </div>
        {/each}
      </div>
    </section>
  {/if}
</div>

<!-- Fullscreen Screenshot Preview Lightbox -->
{#if screenshotModal && urlReport?.urlscan.screenshotDataUrl}
  <!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
  <div
    class="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-6 backdrop-blur-xs"
    onclick={(e) => {
      if (e.target === e.currentTarget) screenshotModal = false;
    }}
    onkeydown={(e) => {
      if (e.key === 'Escape') screenshotModal = false;
    }}
  >
    <div
      role="dialog"
      aria-modal="true"
      class="relative max-h-[90vh] max-w-[92vw] overflow-auto rounded-2xl border border-border-strong bg-panel p-3 shadow-2xl"
    >
      <div class="mb-2 flex items-center justify-between gap-4 px-1">
        <span class="truncate font-mono text-[12px] text-ink-muted">
          云端实拍截图 · {urlReport.urlscan.finalUrl ?? urlReport.offline.normalizedUrl}
        </span>
        <button
          type="button"
          onclick={() => (screenshotModal = false)}
          class="rounded-lg p-1 text-ink-muted hover:bg-panel-alt hover:text-ink cursor-pointer"
        >
          <X size={16} />
        </button>
      </div>
      <img
        src={urlReport.urlscan.screenshotDataUrl}
        alt="urlscan.io 云端网页高清截图"
        class="max-h-[80vh] w-auto rounded-xl border border-border"
      />
    </div>
  </div>
{/if}
