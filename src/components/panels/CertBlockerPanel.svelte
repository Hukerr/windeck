<script lang="ts">
  import { onMount } from 'svelte';
  import {
    AlertTriangle,
    FolderOpen,
    RefreshCw,
    ShieldAlert,
    ShieldBan,
    ShieldCheck,
    Star,
    Undo2,
  } from 'lucide-svelte';
  import { api, formatApiError } from '../../lib/api';
  import { appStore } from '../../lib/stores/app.svelte';
  import type { DisallowedCertInfo, FileCertPreview } from '../../lib/types';

  let isSimple = $derived(appStore.settings.uiMode === 'simple');
  let certs = $state<DisallowedCertInfo[]>([]);
  let windeckTracked = $state<Set<string>>(new Set());
  let loading = $state(false);
  let busy = $state(false);
  let inspectPath = $state('');
  let preview = $state<FileCertPreview | null>(null);
  let inspecting = $state(false);
  let confirmUnblockKey = $state<string | null>(null);

  let systemRevokedCount = $derived(
    certs.filter((c) => !windeckTracked.has(c.thumbprint.toUpperCase())).length,
  );

  onMount(() => {
    if (appStore.inTauri) void loadCerts();
  });

  function isWindeckCert(c: DisallowedCertInfo): boolean {
    return windeckTracked.has(c.thumbprint.toUpperCase());
  }

  async function refreshTrackedFromAudits() {
    try {
      const audits = await api.listAudits({ limit: 500, moduleFilter: 'security' });
      const tracked = new Set<string>();
      // Audits return newest-first; replay oldest-first to reconstruct WinDeck-managed cert state.
      for (let i = audits.length - 1; i >= 0; i--) {
        const a = audits[i];
        if (a.actionId !== 'security.cert.block' && a.actionId !== 'security.cert.unblock') {
          continue;
        }
        if (a.status !== 'success' && a.status !== 'rolled_back') continue;
        try {
          const afterObj = JSON.parse(a.afterJson) as { thumbprint?: string } | null;
          const beforeObj = JSON.parse(a.beforeJson) as { thumbprint?: string } | null;
          const tp = (afterObj?.thumbprint || beforeObj?.thumbprint || '').trim().toUpperCase();
          if (tp.length !== 40) continue;
          if (a.actionId === 'security.cert.block') {
            if (a.status === 'success') tracked.add(tp);
            else if (a.status === 'rolled_back') tracked.delete(tp);
          } else if (a.actionId === 'security.cert.unblock') {
            if (a.status === 'success') tracked.delete(tp);
            else if (a.status === 'rolled_back') tracked.add(tp);
          }
        } catch {
          // ignore malformed audit payload
        }
      }
      windeckTracked = tracked;
    } catch {
      // keep existing set if audit query fails
    }
  }

  async function loadCerts() {
    loading = true;
    confirmUnblockKey = null;
    try {
      const [list] = await Promise.all([
        api.listDisallowedCerts(true),
        refreshTrackedFromAudits(),
      ]);
      certs = list;
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      loading = false;
    }
  }

  async function pickFile() {
    try {
      const p = await api.pickPathDialog({
        pickFolder: false,
        title: '选择要读取数字签名的安装包 / 程序 / 证书',
        filterLabel: '程序或证书 (*.exe;*.msi;*.dll;*.cer;*.crt)',
        filterSpec: '*.exe;*.msi;*.dll;*.cer;*.crt',
      });
      if (p) {
        inspectPath = p;
        await runInspect();
      }
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    }
  }

  async function runInspect() {
    if (!inspectPath.trim()) return;
    inspecting = true;
    preview = null;
    try {
      preview = await api.inspectFileCert(inspectPath);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      inspecting = false;
    }
  }

  async function blockPreviewCert() {
    if (!preview || !preview.signed || preview.isMicrosoftWarning || busy) return;
    busy = true;
    appStore.busyLabel = `正在拉黑发布者「${preview.friendlyPublisher}」证书…`;
    try {
      const res = await api.executeAction('security.cert.block', {
        certBase64: preview.certBase64,
        thumbprint: preview.thumbprint,
        publisher: preview.friendlyPublisher,
        scope: 'machine',
      });
      appStore.pushToast('ok', res.message);
      const nextTracked = new Set(windeckTracked);
      nextTracked.add(preview.thumbprint.toUpperCase());
      windeckTracked = nextTracked;
      preview = { ...preview, alreadyBlocked: true };
      await Promise.all([loadCerts(), appStore.refreshElevation(), appStore.refreshAudits()]);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      busy = false;
      appStore.busyLabel = null;
    }
  }

  async function unblockCert(c: DisallowedCertInfo, confirmedSystemRevoked: boolean) {
    if (busy) return;
    busy = true;
    confirmUnblockKey = null;
    appStore.busyLabel = `正在解除拦截「${c.friendlyPublisher}」…`;
    try {
      const res = await api.executeAction('security.cert.unblock', {
        thumbprint: c.thumbprint,
        scope: c.scope,
        confirmSystemRevoked: confirmedSystemRevoked,
      });
      appStore.pushToast('ok', res.message);
      const nextTracked = new Set(windeckTracked);
      nextTracked.delete(c.thumbprint.toUpperCase());
      windeckTracked = nextTracked;
      await Promise.all([loadCerts(), appStore.refreshElevation(), appStore.refreshAudits()]);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      busy = false;
      appStore.busyLabel = null;
    }
  }
</script>

<section class="rounded-xl border border-border bg-panel p-4 space-y-4" data-qs-busy={confirmUnblockKey ? true : undefined}>
  <div class="flex flex-wrap items-start justify-between gap-3">
    <div class="space-y-0.5">
      <div class="flex items-center gap-2">
        <ShieldBan size={16} class="text-danger" />
        <h3 class="text-[14.5px] font-semibold text-ink">
          {isSimple ? '流氓软件签名拦截（源头禁装）' : '不受信任发布者证书管理 (Disallowed Store)'}
        </h3>
      </div>
      <p class="text-[12px] text-ink-subtle">
        把流氓软件/全家桶厂商的代码签名证书拉入系统黑名单后，Windows 会从源头阻止该厂商签名的安装包和程序运行。<strong>根/中间 CA 证书、非代码签名证书与微软/WHQL 官方证书均已硬锁定禁止拉黑</strong>，所有拦截均可一键撤销。
      </p>
    </div>
    <div class="flex items-center gap-1.5">
      <button
        type="button"
        onclick={() =>
          void appStore.toggleFavorite({
            route: 'security',
            tab: 'certs',
            label: '流氓证书拦截',
            desc: '通过系统不信任证书列表从源头阻止流氓软件运行',
          })}
        class="rounded-lg border border-border bg-surface p-1.5 text-ink-subtle hover:text-ink cursor-pointer"
        title="收藏到首页"
      >
        <Star
          size={13.5}
          class={appStore.isFavorite('security', 'certs') ? 'text-warn' : ''}
          fill={appStore.isFavorite('security', 'certs') ? 'currentColor' : 'none'}
        />
      </button>
      <button
        type="button"
        onclick={loadCerts}
        disabled={loading}
        class="rounded-lg border border-border bg-surface p-1.5 text-ink-muted hover:text-ink cursor-pointer"
        title="刷新列表"
      >
        <RefreshCw size={13.5} class={loading ? 'animate-spin' : ''} />
      </button>
    </div>
  </div>

  <!-- Pick exe/cer to inspect -->
  <div class="rounded-lg border border-border bg-surface/50 p-3.5 space-y-3">
    <div class="text-[12.5px] font-medium text-ink">从安装包 / 程序 / 代码签名证书提取并拉黑</div>
    <div class="flex flex-wrap gap-2">
      <input
        bind:value={inspectPath}
        onkeydown={(e) => e.key === 'Enter' && void runInspect()}
        type="text"
        placeholder="选择可疑的 .exe / .msi / .cer 文件…"
        class="min-w-[220px] flex-1 rounded-lg border border-border bg-panel px-3 py-1.5 font-mono text-[12px] text-ink outline-none focus:border-accent"
      />
      <button
        type="button"
        onclick={pickFile}
        class="flex items-center gap-1 rounded-lg border border-border bg-panel px-3 py-1.5 text-[12px] text-ink hover:border-accent cursor-pointer"
      >
        <FolderOpen size={13} /> 选择文件
      </button>
      <button
        type="button"
        onclick={runInspect}
        disabled={inspecting || !inspectPath.trim()}
        class="rounded-lg bg-accent px-3.5 py-1.5 text-[12px] font-medium text-white disabled:opacity-40 cursor-pointer"
      >
        {inspecting ? '读取中…' : '解析签名'}
      </button>
    </div>

    {#if preview}
      {#if !preview.signed}
        <div class="rounded-lg border border-border bg-panel px-3 py-2 text-[12px] text-ink-subtle">
          该文件没有数字签名（状态：{preview.status}），无法通过证书方式拦截。
        </div>
      {:else}
        <div class="rounded-lg border {preview.isMicrosoftWarning ? 'border-danger/50 bg-danger/5' : 'border-accent/40 bg-panel'} p-3 space-y-2 text-[12px]">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div>
              <div class="text-[13px] font-semibold text-ink">
                发布者：{preview.friendlyPublisher}
              </div>
              <div class="text-[11px] text-ink-subtle">
                有效期至 {preview.notAfter} · 签名状态 {preview.status}
              </div>
              {#if !isSimple}
                <div class="mt-0.5 break-all font-mono text-[10.5px] text-ink-subtle">
                  SHA-1: {preview.thumbprint}
                </div>
                <div class="break-all font-mono text-[10.5px] text-ink-subtle">
                  Subject: {preview.subject}
                </div>
              {/if}
            </div>
            {#if preview.isMicrosoftWarning}
              <span class="flex items-center gap-1 rounded-md bg-danger/15 px-2.5 py-1 text-[11.5px] font-medium text-danger">
                <AlertTriangle size={13} /> 微软/WHQL 官方保护证书（禁止拉黑）
              </span>
            {:else if preview.alreadyBlocked}
              <span class="flex items-center gap-1 rounded-md bg-ok/15 px-2.5 py-1 text-[11.5px] font-medium text-ok">
                <ShieldCheck size={13} /> 已在拦截列表
              </span>
            {:else}
              <button
                type="button"
                onclick={blockPreviewCert}
                disabled={busy}
                class="flex items-center gap-1 rounded-lg bg-danger px-3 py-1.5 text-[12px] font-medium text-white hover:opacity-90 disabled:opacity-50 cursor-pointer"
              >
                <ShieldBan size={13} /> 加入黑名单 (UAC)
              </button>
            {/if}
          </div>
        </div>
      {/if}
    {/if}
  </div>

  <!-- Currently Disallowed Certs -->
  <div class="space-y-2">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <div class="text-[12.5px] font-medium text-ink">
        当前「不受信任的证书」存储（{certs.length} 条）
      </div>
      {#if systemRevokedCount > 0}
        <span class="text-[11px] text-warn">
          其中 {systemRevokedCount} 条为系统内置/原有吊销证书（请勿轻易解除）
        </span>
      {/if}
    </div>

    {#if systemRevokedCount > 0}
      <div class="flex items-start gap-2 rounded-lg border border-warn/40 bg-warn/10 px-3 py-2 text-[11.5px] text-ink">
        <AlertTriangle size={14} class="mt-0.5 shrink-0 text-warn" />
        <span>
          标记为「系统内置吊销」的证书并非由 WinDeck 添加，通常是 Windows Update 吊销的恶意软件或受损 CA 证书（如过期/泄露签名）。解除此类证书会降低系统安全性，仅建议操作带有「WinDeck 拉黑」标记的条目。
        </span>
      </div>
    {/if}

    {#if certs.length === 0}
      <div class="rounded-lg border border-dashed border-border py-8 text-center text-[12.5px] text-ink-subtle">
        当前系统的「不受信任的证书」存储为空。
      </div>
    {:else}
      <div class="max-h-80 overflow-y-auto divide-y divide-border rounded-lg border border-border">
        {#each certs as c (`${c.scope}-${c.thumbprint}`)}
          {@const rowKey = `${c.scope}-${c.thumbprint}`}
          {@const owned = isWindeckCert(c)}
          <div class="space-y-2 px-3.5 py-2.5">
            <div class="flex flex-wrap items-center justify-between gap-3">
              <div class="min-w-0 flex-1 space-y-0.5">
                <div class="flex flex-wrap items-center gap-1.5">
                  <span class="truncate text-[13px] font-medium text-ink">{c.friendlyPublisher}</span>
                  {#if owned}
                    <span class="rounded-full bg-accent-soft px-2 py-0.5 text-[10px] font-medium text-accent">
                      WinDeck 拉黑
                    </span>
                  {:else}
                    <span
                      class="rounded-full bg-danger/15 px-2 py-0.5 text-[10px] font-medium text-danger"
                      title="非 WinDeck 添加，极可能为 Windows Update 吊销的恶意或受损证书"
                    >
                      系统内置吊销
                    </span>
                  {/if}
                  <span class="rounded bg-surface px-1.5 py-0.5 text-[10px] text-ink-subtle ring-1 ring-border">
                    {c.scope === 'machine' ? '整机生效' : '仅当前用户'}
                  </span>
                </div>
                <div class="text-[11px] text-ink-subtle">
                  过期时间：{c.notAfter}
                  {#if !isSimple}
                    · <code class="font-mono">{c.thumbprint}</code>
                  {/if}
                </div>
              </div>
              {#if confirmUnblockKey !== rowKey}
                <button
                  type="button"
                  onclick={() => (confirmUnblockKey = rowKey)}
                  disabled={busy}
                  class="flex shrink-0 items-center gap-1 rounded-md border px-2.5 py-1 text-[11.5px] disabled:opacity-40 cursor-pointer {owned
                    ? 'border-border bg-surface text-ink hover:border-ok hover:text-ok'
                    : 'border-danger/40 bg-danger/5 text-danger hover:bg-danger/15'}"
                >
                  <Undo2 size={12} /> 解除拦截
                </button>
              {/if}
            </div>

            {#if confirmUnblockKey === rowKey}
              <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border px-3 py-2 text-[11.5px] {owned ? 'border-border bg-surface/80' : 'border-danger/50 bg-danger/10'}">
                <div class="flex items-start gap-2 text-ink">
                  {#if !owned}
                    <ShieldAlert size={14} class="mt-0.5 shrink-0 text-danger" />
                    <span>
                      <strong>高风险警告：</strong>该证书并非由 WinDeck 添加，很可能是 Windows 官方吊销的恶意软件或受损 CA 证书！解除拦截将重新信任它，确定继续？
                    </span>
                  {:else}
                    <span>确定要解除对「{c.friendlyPublisher}」的证书拦截吗？</span>
                  {/if}
                </div>
                <div class="flex shrink-0 items-center gap-1.5">
                  <button
                    type="button"
                    onclick={() => (confirmUnblockKey = null)}
                    class="rounded border border-border bg-panel px-2.5 py-1 text-[11px] text-ink-subtle hover:text-ink cursor-pointer"
                  >
                    {owned ? '取消' : '保持拦截'}
                  </button>
                  <button
                    type="button"
                    disabled={busy}
                    onclick={() => void unblockCert(c, !owned)}
                    class="rounded px-2.5 py-1 text-[11px] font-medium text-white disabled:opacity-50 cursor-pointer {owned ? 'bg-accent' : 'bg-danger'}"
                  >
                    {owned ? '确认解除' : '确认解除系统吊销'}
                  </button>
                </div>
              </div>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
  </div>
</section>
