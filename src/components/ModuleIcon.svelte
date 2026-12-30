<script lang="ts">
  import {
    Clock,
    Gamepad2,
    HardDrive,
    History,
    LayoutDashboard,
    MonitorSpeaker,
    Network,
    Package,
    Rocket,
    ServerCog,
    Settings,
    ShieldCheck,
    SlidersHorizontal,
    Wrench,
    Zap,
  } from 'lucide-svelte';
  import type { RouteId } from '../lib/types';

  interface Props {
    route: RouteId;
    size?: number;
    class?: string;
  }

  let { route, size = 16, class: className = '' }: Props = $props();
</script>

{#if route === 'overview'}
  <LayoutDashboard {size} class={className} />
{:else if route === 'startup'}
  <Rocket {size} class={className} />
{:else if route === 'power'}
  <Zap {size} class={className} />
{:else if route === 'schedule'}
  <Clock {size} class={className} />
{:else if route === 'services'}
  <ServerCog {size} class={className} />
{:else if route === 'network'}
  <Network {size} class={className} />
{:else if route === 'streaming'}
  <Gamepad2 {size} class={className} />
{:else if route === 'display'}
  <MonitorSpeaker {size} class={className} />
{:else if route === 'software'}
  <Package {size} class={className} />
{:else if route === 'system'}
  <SlidersHorizontal {size} class={className} />
{:else if route === 'hardware'}
  <HardDrive {size} class={className} />
{:else if route === 'toolbox'}
  <Wrench {size} class={className} />
{:else if route === 'security'}
  <ShieldCheck {size} class={className} />
{:else if route === 'audit'}
  <History {size} class={className} />
{:else}
  <Settings {size} class={className} />
{/if}
