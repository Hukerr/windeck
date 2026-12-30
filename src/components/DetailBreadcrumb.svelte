<script lang="ts">
  import { ChevronDown, Star } from 'lucide-svelte';
  import { getHubAllFeatures } from '../lib/navigation';
  import { prefetchView } from '../lib/routes';
  import { appStore } from '../lib/stores/app.svelte';
  import FeatureIcon from './FeatureIcon.svelte';

  let menuOpen = $state(false);

  let loc = $derived(appStore.currentLocation);
  let hub = $derived(loc.hub);
  let feature = $derived(loc.feature);
  let advanced = $derived(loc.advanced);
  let siblings = $derived(hub ? getHubAllFeatures(hub) : []);
  let isSimple = $derived(appStore.settings.uiMode === 'simple');

  let favRoute = $derived(feature?.route ?? advanced?.route ?? appStore.activeRoute);
  let favTab = $derived(feature ? feature.tab : advanced ? advanced.tab : appStore.resolvedTab);
  let favLabel = $derived(feature?.title ?? advanced?.label ?? '');
  let favDesc = $derived(feature?.desc ?? advanced?.desc ?? '');
  let isFav = $derived(appStore.isFavorite(favRoute, favTab));

  function toggleFav() {
    if (!favLabel) return;
    void appStore.toggleFavorite({
      route: favRoute,
      tab: favTab,
      label: favLabel,
      desc: favDesc,
    });
  }
</script>

{#if hub || advanced}
  <div class="mx-auto mb-4 {isSimple ? 'max-w-5xl' : 'max-w-6xl'}">
    <div class="flex flex-wrap items-center justify-between gap-2">
      {#if feature || advanced}
        {@const entry = feature ?? advanced!}
        <div class="flex min-w-0 items-center gap-3">
          {#if entry.icon}
            <span class="wd-mac-badge flex h-8 w-8 shrink-0 items-center justify-center rounded-[9px] text-white"
              style="background: {entry.iconBg};" aria-hidden="true">
              <FeatureIcon name={entry.icon} size={17} />
            </span>
          {/if}
          <h1 class="text-[22px] leading-tight font-semibold tracking-tight text-ink">{favLabel}</h1>
        </div>
      {/if}

      <!-- Right: Sibling quick-switcher + Star to Home -->
      <div class="flex shrink-0 items-center gap-1.5">
        {#if hub && siblings.length > 1}
          <div class="relative">
            <button
              type="button"
              aria-expanded={menuOpen}
              onclick={() => (menuOpen = !menuOpen)}
              class="inline-flex items-center gap-1 rounded-full border border-border bg-panel/85 px-2.5 py-1 text-[11.5px] font-medium text-ink-muted hover:border-border-strong hover:text-ink cursor-pointer"
            >
              <span>切换同组功能</span>
              <ChevronDown size={12.5} class="transition-transform {menuOpen ? 'rotate-180' : ''}" />
            </button>

            {#if menuOpen}
              <!-- svelte-ignore a11y_no_static_element_interactions -->
              <div
                class="fixed inset-0 z-30"
                onclick={() => (menuOpen = false)}
                onkeydown={(e) => {
                  if (e.key === 'Escape') menuOpen = false;
                }}
              ></div>
              <div
                class="dialog-in absolute right-0 z-40 mt-1.5 w-64 overflow-hidden rounded-xl border border-border-strong p-1.5 shadow-xl backdrop-blur-2xl"
                style="background-color: color-mix(in srgb, var(--bg-solid) 94%, transparent);"
              >
                <div class="px-2.5 py-1 text-[10.5px] font-semibold text-ink-subtle">
                  {hub.label}（{siblings.length} 项）
                </div>
                <div class="max-h-72 space-y-0.5 overflow-y-auto">
                  {#each siblings as item (item.id)}
                    {@const active = feature?.id === item.id}
                    <button
                      type="button"
                      onmouseenter={() => prefetchView(item.route)}
                      onclick={() => {
                        menuOpen = false;
                        appStore.navigate(item.route, item.tab, item.title, hub.id);
                      }}
                      class="flex w-full items-center gap-2.5 rounded-lg px-2 py-1.5 text-left text-[12px] transition-colors cursor-pointer {active
                        ? 'bg-accent-soft font-semibold text-ink'
                        : 'text-ink-muted hover:bg-panel-alt hover:text-ink'}"
                    >
                      {#if item.icon}
                        <span
                          class="flex h-5 w-5 shrink-0 items-center justify-center rounded-[5px] text-white"
                          style="background: {item.iconBg};"
                          aria-hidden="true"
                        >
                          <FeatureIcon name={item.icon} size={11} />
                        </span>
                      {/if}
                      <span class="truncate">{item.title}</span>
                    </button>
                  {/each}
                </div>
              </div>
            {/if}
          </div>
        {/if}

        <button
          type="button"
          onclick={toggleFav}
          title={isFav ? '已收藏到首页常用，点击取消' : '收藏到首页「我的常用」'}
          class="inline-flex items-center gap-1 rounded-full border border-border bg-panel/85 px-2.5 py-1 text-[11.5px] font-medium transition-colors cursor-pointer {isFav
            ? 'border-warn/40 bg-warn/10 text-warn'
            : 'text-ink-muted hover:border-border-strong hover:text-ink'}"
        >
          <Star size={12} fill={isFav ? 'currentColor' : 'none'} />
          <span>{isFav ? '已收藏' : '收藏'}</span>
        </button>
      </div>
    </div>
  </div>
{/if}
