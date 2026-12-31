<script lang="ts">
  import { version as packageVersion } from '../../package.json';
  import { ChevronDown, ChevronRight, LayoutDashboard, Minimize2, Power, Settings } from 'lucide-svelte';
  import { formatBytes } from '../lib/format';
  import { ADVANCED_NAV_ITEMS, PRIMARY_HUBS, type PrimaryHubId } from '../lib/navigation';
  import { prefetchView } from '../lib/routes';
  import { appStore } from '../lib/stores/app.svelte';
  import FeatureIcon from './FeatureIcon.svelte';
  import SeasonLandscape from './SeasonLandscape.svelte';
  import SeasonMark from './SeasonMark.svelte';
  import WinDeckLogo from './WinDeckLogo.svelte';

  let currentLoc = $derived(appStore.currentLocation);
  let isHomeActive = $derived(appStore.activeHub === null && appStore.activeRoute === 'overview');
  let isSettingsActive = $derived(appStore.activeHub === null && appStore.activeRoute === 'settings');
  let hasUnreadIp = $derived((appStore.ipTick?.snapshot.unreadChanges ?? 0) > 0);
  let hasLowBattery = $derived(
    (appStore.btTick?.devices ?? []).some(
      (d) => d.batteryPercent !== null && d.batteryPercent <= 20,
    ),
  );

  function isHubActive(hubId: PrimaryHubId): boolean {
    if (appStore.activeHub === hubId) return true;
    return appStore.activeHub === null && currentLoc.hub?.id === hubId;
  }

  function prefetchHub(hubId: PrimaryHubId) {
    const hub = PRIMARY_HUBS.find((h) => h.id === hubId);
    if (!hub) return;
    for (const r of hub.prefetchRoutes) {
      prefetchView(r);
    }
  }
</script>

<aside class="wd-sidebar-glass flex shrink-0 flex-col overflow-hidden select-none">
  <!-- Brand (draggable frameless region) -->
  <div data-tauri-drag-region class="flex h-16 shrink-0 items-center gap-2.5 px-3.5">
    <WinDeckLogo size={20} variant="badge" />
    <div class="flex min-w-0 flex-col items-start leading-tight min-[1190px]:flex-row min-[1190px]:items-baseline min-[1190px]:gap-1.5 pointer-events-none">
      <span class="text-[17px] font-semibold tracking-tight text-ink">WinDeck</span>
      <span class="font-mono text-[11px] text-ink-subtle">
        v{appStore.overview?.appVersion ?? packageVersion}
      </span>
    </div>
    {#if appStore.decoration}
      <span class="pointer-events-none ml-auto shrink-0"><SeasonMark motif={appStore.decoration.motif} size={24} /></span>
    {/if}
  </div>

  <!-- 7 Clean Intent-Based Primary Destinations + Collapsible Advanced Drawer -->
  <nav class="flex min-h-0 flex-1 flex-col overflow-y-auto px-2.5 pb-2" aria-label="主导航">
    <div class="shrink-0 space-y-1.5">
      <!-- 1. Home Workbench -->
      <button
        type="button"
        onmouseenter={() => prefetchView('overview')}
        aria-current={isHomeActive ? 'page' : undefined}
        onfocus={() => prefetchView('overview')}
        onclick={() => appStore.navigate('overview')}
        class="group relative flex w-full items-center gap-2.5 rounded-[10px] px-2.5 py-[7px] text-left text-[13px] cursor-pointer {isHomeActive
          ? 'wd-sidebar-item-active font-semibold text-ink'
          : 'wd-sidebar-item font-normal text-ink-muted hover:text-ink'}"
      >
        <span
          class="wd-mac-badge flex h-[22px] w-[22px] shrink-0 items-center justify-center rounded-[6px] text-white"
          style="background: linear-gradient(180deg, #3b9eff 0%, #0071e3 100%);"
          aria-hidden="true"
        >
          <LayoutDashboard size={15} />
        </span>
        <span class="flex-1 truncate">首页工作台</span>
      </button>

      <!-- 2–7. Six Clean Category Hubs -->
      {#each PRIMARY_HUBS as hub (hub.id)}
        {@const active = isHubActive(hub.id)}
        <button
          type="button"
          onmouseenter={() => prefetchHub(hub.id)}
          aria-current={active ? 'page' : undefined}
          onfocus={() => prefetchHub(hub.id)}
          onclick={() => appStore.openHub(hub.id)}
          class="group relative flex w-full items-center gap-2.5 rounded-[10px] px-2.5 py-[7px] text-left text-[13px] cursor-pointer {active
            ? 'wd-sidebar-item-active font-semibold text-ink'
            : 'wd-sidebar-item font-normal text-ink-muted hover:text-ink'}"
        >
          <span
            class="wd-mac-badge flex h-[22px] w-[22px] shrink-0 items-center justify-center rounded-[6px] text-white"
            style="background: {hub.gradient};"
            aria-hidden="true"
          >
            <FeatureIcon name={hub.icon} size={15} />
          </span>
          <span class="flex-1 truncate">{hub.label}</span>

          {#if hub.id === 'net' && hasUnreadIp}
            <span
              class="h-1.5 w-1.5 shrink-0 rounded-full bg-accent"
              title="有未查看的 IP 变更记录"
            ></span>
          {:else if hub.id === 'devices' && hasLowBattery}
            <span
              class="h-1.5 w-1.5 shrink-0 rounded-full bg-warn"
              title="有无线外设电量偏低"
            ></span>
          {/if}
        </button>
      {/each}
    </div>

    <!-- Collapsible Advanced & Maintenance Drawer (Collapsed by default in Simple Mode) -->
    <div class="mt-4 shrink-0 border-t border-border/60 pt-2.5">
      <button
        type="button"
        onclick={() => (appStore.advancedExpanded = !appStore.advancedExpanded)}
        aria-expanded={appStore.advancedExpanded}
        class="flex w-full items-center justify-between gap-2 rounded-[8px] px-2.5 py-1.5 text-[12px] font-medium text-ink-muted transition-colors hover:bg-panel-alt/60 hover:text-ink cursor-pointer"
      >
        <span class="flex items-center gap-1.5">
          {#if appStore.advancedExpanded}
            <ChevronDown size={13} class="shrink-0" />
          {:else}
            <ChevronRight size={13} class="shrink-0" />
          {/if}
          <span>高级与系统维护</span>
        </span>
        <span class="rounded-full bg-panel-alt px-1.5 py-0.5 font-mono text-[10px] leading-none text-ink-subtle">
          {ADVANCED_NAV_ITEMS.length}
        </span>
      </button>

      {#if appStore.advancedExpanded}
        <div class="mt-1 space-y-0.5">
          {#each ADVANCED_NAV_ITEMS as adv (adv.id)}
            {@const active = appStore.activeHub === null && currentLoc.advanced?.id === adv.id}
            <button
              type="button"
              onmouseenter={() => prefetchView(adv.route)}
              onfocus={() => prefetchView(adv.route)}
              onclick={() => appStore.navigate(adv.route, adv.tab, adv.label)}
              class="group relative flex w-full items-center gap-2.5 rounded-[9px] px-2.5 py-[5.5px] text-left text-[12px] cursor-pointer {active
                ? 'wd-sidebar-item-active font-semibold text-ink'
                : 'wd-sidebar-item font-normal text-ink-muted hover:text-ink'}"
            >
              <span
                class="wd-mac-badge flex h-[19px] w-[19px] shrink-0 items-center justify-center rounded-[5px] text-white"
                style="background: {adv.iconBg};"
                aria-hidden="true"
              >
                <FeatureIcon name={adv.icon} size={11} />
              </span>
              <span class="flex-1 truncate">{adv.label}</span>
            </button>
          {/each}
        </div>
      {/if}
    </div>
    {#if appStore.decoration}<SeasonLandscape look={appStore.decoration} />{/if}
  </nav>

  <!-- Pinned Software Settings -->
  <div class="shrink-0 border-t border-border/60 px-2 py-1.5">
    <button
      type="button"
      onmouseenter={() => prefetchView('settings')}
      onfocus={() => prefetchView('settings')}
      onclick={() => appStore.navigate('settings')}
      class="group relative flex w-full items-center gap-2.5 rounded-[9px] px-2.5 py-[6px] text-left text-[12.5px] cursor-pointer {isSettingsActive
        ? 'wd-sidebar-item-active font-semibold text-ink'
        : 'wd-sidebar-item font-normal text-ink-muted hover:text-ink'}"
    >
      <span
        class="wd-mac-badge flex h-[21px] w-[21px] shrink-0 items-center justify-center rounded-[6px] text-white"
        style="background: linear-gradient(180deg, #9ca3af 0%, #6b7280 100%);"
        aria-hidden="true"
      >
        <Settings size={13.5} />
      </span>
      <span class="flex-1 truncate">软件设置</span>

      {#if appStore.updateStatus?.isStagedReady}
        <span
          title="更新包已通过校验，点击查看更新方式"
          class="rounded-full bg-ok px-1.5 py-0.5 text-[10px] font-semibold leading-none text-white"
        >
          {appStore.updateStatus.download.canApply ? '就绪' : '已下载'}
        </span>
      {:else if appStore.updateStatus?.hasAvailableUpdate ?? appStore.lastUpdateCheck?.hasUpdate}
        <span class="rounded-full bg-accent px-1.5 py-0.5 text-[10px] font-semibold leading-none text-accent-ink">
          新版
        </span>
      {/if}
    </button>
  </div>

  <!-- Quiet single-line footer -->
  <div class="flex h-10 shrink-0 items-center justify-between gap-2 border-t border-border px-3 text-[11.5px] text-ink-muted">
    <span
      class="inline-flex min-w-0 items-center gap-1.5 font-mono tabular-nums"
      title="当前 Rust 主进程工作集；转入纯托盘后会自动释放 WebView2 并回收至 ~0.95 MB"
    >
      <span class="h-1.5 w-1.5 shrink-0 rounded-full bg-ok"></span>
      <span class="truncate">
        {appStore.overview ? formatBytes(appStore.overview.appWorkingSetBytes) : '—'}
      </span>
    </span>
    <div class="flex shrink-0 items-center gap-0.5">
      <button
        type="button"
        onclick={() => appStore.minimizeToTrayOnly()}
        disabled={!appStore.inTauri}
        title="销毁 WebView2 窗口并回收内存，仅留极轻纯 Rust 托盘常驻"
        class="inline-flex items-center gap-1 rounded-md px-1.5 py-1 text-[11.5px] text-ink-muted hover:bg-panel-alt hover:text-ink disabled:opacity-40 cursor-pointer"
      >
        <Minimize2 size={12} />
        <span>托盘</span>
      </button>
      <button
        type="button"
        onclick={() => appStore.quitApp()}
        disabled={!appStore.inTauri}
        title="完全退出 WinDeck（同时回收防休眠与提权 Worker）"
        class="inline-flex items-center justify-center rounded-md p-1 text-ink-subtle hover:bg-danger/15 hover:text-danger disabled:opacity-40 cursor-pointer"
      >
        <Power size={12.5} />
      </button>
    </div>
  </div>
</aside>
