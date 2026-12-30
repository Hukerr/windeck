<script lang="ts">
  import {
    Activity,
    AppWindow,
    Ban,
    Bluetooth,
    Smartphone,
    Box,
    ClipboardList,
    Clock,
    Cpu,
    Crosshair,
    FileCode2,
    FileKey2,
    FolderSearch,
    Gamepad2,
    Gauge,
    Globe,
    HardDrive,
    HardDriveDownload,
    History,
    KeyRound,
    Keyboard,
    Layers,
    Leaf,
    MemoryStick,
    Monitor,
    MousePointer2,
    Package,
    PackageX,
    Palette,
    Pipette,
    Plug,
    Radio,
    Rocket,
    Route,
    ScanEye,
    ScanSearch,
    ServerCog,
    ShieldAlert,
    ShieldCheck,
    Sparkles,
    Terminal,
    Trash2,
    Variable,
    Wifi,
    Wrench,
    Zap,
  } from 'lucide-svelte';
  import type { FeatureIconId } from '../lib/navigation';

  interface Props {
    name: FeatureIconId;
    size?: number;
    class?: string;
  }

  let { name, size = 15, class: className = '' }: Props = $props();
</script>

{#if name === 'palette'}
  <Palette {size} class={className} />
{:else if name === 'mouse-pointer'}
  <MousePointer2 {size} class={className} />
{:else if name === 'crosshair'}
  <Crosshair {size} class={className} />
{:else if name === 'app-window'}
  <AppWindow {size} class={className} />
{:else if name === 'gauge'}
  <Gauge {size} class={className} />
{:else if name === 'activity'}
  <Activity {size} class={className} />
{:else if name === 'globe'}
  <Globe {size} class={className} />
{:else if name === 'route'}
  <Route {size} class={className} />
{:else if name === 'wifi'}
  <Wifi {size} class={className} />
{:else if name === 'key-round'}
  <KeyRound {size} class={className} />
{:else if name === 'file-code'}
  <FileCode2 {size} class={className} />
{:else if name === 'plug'}
  <Plug {size} class={className} />
{:else if name === 'radio'}
  <Radio {size} class={className} />
{:else if name === 'monitor'}
  <Monitor {size} class={className} />
{:else if name === 'gamepad'}
  <Gamepad2 {size} class={className} />
{:else if name === 'smartphone'}
  <Smartphone {size} class={className} />
{:else if name === 'bluetooth'}
  <Bluetooth {size} class={className} />
{:else if name === 'scan-eye'}
  <ScanEye {size} class={className} />
{:else if name === 'scan-search'}
  <ScanSearch {size} class={className} />
{:else if name === 'keyboard'}
  <Keyboard {size} class={className} />
{:else if name === 'rocket'}
  <Rocket {size} class={className} />
{:else if name === 'cpu'}
  <Cpu {size} class={className} />
{:else if name === 'memory'}
  <MemoryStick {size} class={className} />
{:else if name === 'folder-search'}
  <FolderSearch {size} class={className} />
{:else if name === 'sparkles'}
  <Sparkles {size} class={className} />
{:else if name === 'trash'}
  <Trash2 {size} class={className} />
{:else if name === 'hard-drive'}
  <HardDrive {size} class={className} />
{:else if name === 'clipboard-list'}
  <ClipboardList {size} class={className} />
{:else if name === 'package'}
  <Package {size} class={className} />
{:else if name === 'package-x'}
  <PackageX {size} class={className} />
{:else if name === 'driver'}
  <HardDriveDownload {size} class={className} />
{:else if name === 'layers'}
  <Layers {size} class={className} />
{:else if name === 'shield-check'}
  <ShieldCheck {size} class={className} />
{:else if name === 'shield-alert'}
  <ShieldAlert {size} class={className} />
{:else if name === 'wrench'}
  <Wrench {size} class={className} />
{:else if name === 'box'}
  <Box {size} class={className} />
{:else if name === 'file-key'}
  <FileKey2 {size} class={className} />
{:else if name === 'pipette'}
  <Pipette {size} class={className} />
{:else if name === 'zap'}
  <Zap {size} class={className} />
{:else if name === 'leaf'}
  <Leaf {size} class={className} />
{:else if name === 'clock'}
  <Clock {size} class={className} />
{:else if name === 'server'}
  <ServerCog {size} class={className} />
{:else if name === 'variable'}
  <Variable {size} class={className} />
{:else if name === 'terminal'}
  <Terminal {size} class={className} />
{:else if name === 'ban'}
  <Ban {size} class={className} />
{:else}
  <History {size} class={className} />
{/if}
