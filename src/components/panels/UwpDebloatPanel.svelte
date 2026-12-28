<script lang="ts">
  import { onMount } from 'svelte';
  import {
    ExternalLink,
    Loader2,
    Lock,
    Package,
    RefreshCw,
    Search,
    ShieldAlert,
    Trash2,
  } from 'lucide-svelte';
  import { api, formatApiError } from '../../lib/api';
  import { appStore } from '../../lib/stores/app.svelte';
  import type { UwpAppItem } from '../../lib/types';

  let apps = $state<UwpAppItem[]>([]);
  let loading = $state(false);
  let tierFilter = $state<'safe' | 'caution' | 'all' | 'locked'>('safe');
  let query = $state('');
  let allUsers = $state(false);
  let confirmPkg = $state<UwpAppItem | null>(null);
  let removing = $state<string | null>(null);

  let isSimple = $derived(appStore.settings.uiMode === 'simple');

  let counts = $derived({
    safe: apps.filter((a) => a.tier === 'safe').length,
    caution: apps.filter((a) => a.tier === 'caution').length,
    locked: apps.filter((a) => a.tier === 'locked').length,
  });

  let filtered = $derived.by(() => {
    const q = query.trim().toLowerCase();
    return apps.filter((a) => {
      if (tierFilter !== 'all' && a.tier !== tierFilter) return false;
      if (!q) return true;
      return (
        a.displayName.toLowerCase().includes(q) ||
        a.name.toLowerCase().includes(q) ||
        a.friendlyDesc.toLowerCase().includes(q) ||
        a.category.toLowerCase().includes(q)
      );
    });
  });

  onMount(() => {
    if (appStore.inTauri) void loadUwp();
  });

  async function loadUwp() {
    if (!appStore.inTauri) return;
    loading = true;
    try {
      apps = await api.listUwpApps();
    } catch (err) {
      appStore.pushToast('error', `读取预装 UWP 应用失败：${formatApiError(err)}`);
    } finally {
      loading = false;
    }
  }

  async function removeApp(item: UwpAppItem) {
    if (item.isSystemCore || removing) return;
    removing = item.packageFullName;
    confirmPkg = null;
    appStore.busyLabel = `正在卸载「${item.displayName}」…`;
    try {
      const res = await api.executeAction('software.uwp.remove', {
        packageFullName: item.packageFullName,
        displayName: item.displayName,
        allUsers: !isSimple && allUsers,
      });
      appStore.pushToast('ok', res.message);
      await Promise.all([loadUwp(), appStore.refreshElevation(), appStore.refreshAudits()]);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      removing = null;
      appStore.busyLabel = null;
    }
  }
</script>

<div class="space-y-4" data-qs-busy={confirmPkg || removing ? true : undefined}>
  <section class="rounded-xl border border-border bg-panel p-5">
    <div class="flex flex-wrap items-start justify-between gap-3">
      <div class="space-y-1">
        <div class="flex items-center gap-2">
          <Package class="h-4.5 w-4.5 text-accent" />
          <h3 class="text-[15px] font-semibold text-ink">
            {isSimple ? 'Windows 预装应用精简（安全去臃肿）' : 'UWP / Appx 预装包管理（核心硬锁定）'}
          </h3>
        </div>
        <p class="text-[12px] text-ink-subtle">
          {#if isSimple}
            默认只显示「安全可删」的预装冗余软件（如 Copilot、微软资讯、天气、纸牌等）。微软商店、安全中心、任务栏搜索 (BingSearch)、开始菜单与 WinUI 3 运行时等核心组件已彻底锁定，不怕误删。
          {:else}
            自动过滤 Framework / Resource 包；前后端与提权 Worker 双重校验 `NonRemovable`、`IsFramework`、`IsResourcePackage`、`SignatureKind=System` 与 Win11 26H2 核心白名单锁。
          {/if}
        </p>
      </div>
      <button
        type="button"
        onclick={loadUwp}
        disabled={loading}
        class="inline-flex items-center gap-1.5 rounded-lg border border-border bg-surface px-3 py-1.5 text-[12px] font-medium text-ink hover:border-accent/50 disabled:opacity-50"
      >
        {#if loading}<Loader2 class="h-3.5 w-3.5 animate-spin" />{:else}<RefreshCw class="h-3.5 w-3.5" />{/if}
        <span>刷新列表</span>
      </button>
    </div>

    <div class="mt-4 flex flex-wrap items-center justify-between gap-3">
      <div class="flex flex-wrap items-center gap-1.5">
        {#each [
          { id: 'safe', label: `安全可删 (${counts.safe})` },
          { id: 'caution', label: `谨慎卸载 (${counts.caution})` },
          { id: 'all', label: `全部 (${apps.length})` },
          { id: 'locked', label: `核心锁定 (${counts.locked})` },
        ] as p (p.id)}
          <button
            type="button"
            onclick={() => (tierFilter = p.id as typeof tierFilter)}
            class="rounded-full px-3 py-1 text-[11.5px] font-medium transition {tierFilter === p.id
              ? 'bg-accent text-white'
              : 'border border-border bg-surface text-ink-subtle hover:text-ink'}"
          >
            {p.label}
          </button>
        {/each}
      </div>

      <div class="flex flex-wrap items-center gap-2">
        {#if !isSimple}
          <label class="flex cursor-pointer items-center gap-1.5 text-[11.5px] text-ink-subtle select-none">
            <input type="checkbox" bind:checked={allUsers} class="h-3.5 w-3.5 accent-accent" />
            <span>-AllUsers（需管理员）</span>
          </label>
        {/if}
        <div class="relative">
          <Search class="pointer-events-none absolute top-1/2 left-2.5 h-3.5 w-3.5 -translate-y-1/2 text-ink-subtle" />
          <input
            type="text"
            bind:value={query}
            placeholder="搜索应用名称…"
            class="w-48 rounded-lg border border-border bg-surface py-1.5 pr-3 pl-8 text-[12px] text-ink outline-none focus:border-accent"
          />
        </div>
      </div>
    </div>

    {#if !isSimple && allUsers}
      <div class="mt-3 flex items-start gap-2 rounded-lg border border-warn/45 bg-warn/10 px-3 py-2 text-[11.5px] text-ink">
        <ShieldAlert class="mt-0.5 h-3.5 w-3.5 shrink-0 text-warn" />
        <span>
          <strong>注意：已勾选 -AllUsers。</strong>将同时从所有用户及本地暂存移除该应用包，卸载后本地 PowerShell 离线注册将无法恢复，日后必须联网通过 <strong>Microsoft Store</strong> 重新安装。
        </span>
      </div>
    {/if}
  </section>

  {#if loading && apps.length === 0}
    <div class="flex items-center justify-center gap-2 rounded-xl border border-border bg-panel py-12 text-[12.5px] text-ink-subtle">
      <Loader2 class="h-4 w-4 animate-spin text-accent" />
      <span>正在读取已安装的 UWP 预装应用…</span>
    </div>
  {:else if filtered.length === 0}
    <div class="rounded-xl border border-dashed border-border bg-panel py-10 text-center text-[12.5px] text-ink-subtle">
      {tierFilter === 'safe' && !query ? '太干净了！当前没有检测到常见的冗余预装应用。' : '没有匹配的 UWP 应用。'}
    </div>
  {:else}
    <div class="space-y-2">
      {#each filtered as app (app.packageFullName)}
        <div class="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-panel px-4 py-3">
          <div class="min-w-0 flex-1 space-y-0.5">
            <div class="flex flex-wrap items-center gap-2">
              <span class="text-[13.5px] font-semibold text-ink">{app.displayName}</span>
              <span class="rounded-full px-2 py-0.5 text-[10.5px] font-medium {app.tier === 'safe'
                ? 'bg-ok/15 text-ok'
                : app.tier === 'caution'
                  ? 'bg-warn/15 text-warn'
                  : 'bg-surface text-ink-subtle ring-1 ring-border'}">
                {app.tierLabel}
              </span>
              <span class="text-[11px] text-ink-subtle">{app.category}</span>
            </div>
            <p class="text-[12px] text-ink-subtle">{app.friendlyDesc}</p>
            {#if !isSimple}
              <div class="truncate font-mono text-[10.5px] text-ink-subtle">
                {app.packageFullName} · v{app.version}
              </div>
            {/if}
          </div>

          <div class="flex shrink-0 items-center gap-2">
            {#if app.storeUrl}
              <a
                href={app.storeUrl}
                class="inline-flex items-center gap-1 rounded-md border border-border bg-surface px-2 py-1 text-[11px] text-ink-subtle hover:text-accent"
                title="在微软商店查看 / 日后可一键装回"
              >
                <ExternalLink class="h-3 w-3" />
                <span>商店</span>
              </a>
            {/if}
            {#if app.isSystemCore}
              <span class="inline-flex items-center gap-1 rounded-lg border border-border bg-surface px-2.5 py-1.5 text-[11.5px] text-ink-subtle">
                <Lock class="h-3.5 w-3.5" />
                <span>已锁定</span>
              </span>
            {:else if confirmPkg?.packageFullName === app.packageFullName}
              <button
                type="button"
                onclick={() => (confirmPkg = null)}
                class="rounded-md border border-border px-2.5 py-1 text-[11.5px] text-ink-subtle hover:text-ink"
              >
                取消
              </button>
              <button
                type="button"
                onclick={() => removeApp(app)}
                class="inline-flex items-center gap-1 rounded-md bg-danger px-2.5 py-1 text-[11.5px] font-medium text-white hover:brightness-110"
              >
                <ShieldAlert class="h-3.5 w-3.5" />
                <span>确认卸载</span>
              </button>
            {:else}
              <button
                type="button"
                onclick={() => (confirmPkg = app)}
                disabled={!!removing}
                class="inline-flex items-center gap-1 rounded-lg border border-border bg-surface px-3 py-1.5 text-[12px] font-medium text-ink transition hover:border-danger/60 hover:text-danger disabled:opacity-50"
              >
                {#if removing === app.packageFullName}
                  <Loader2 class="h-3.5 w-3.5 animate-spin" />
                {:else}
                  <Trash2 class="h-3.5 w-3.5" />
                {/if}
                <span>卸载</span>
              </button>
            {/if}
          </div>
        </div>
      {/each}
    </div>
  {/if}
</div>
