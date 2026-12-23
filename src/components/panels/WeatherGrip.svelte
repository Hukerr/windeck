<script lang="ts">
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { GripVertical, Pin, X } from 'lucide-svelte';
  import { api, formatApiError } from '../../lib/api';
  import { appStore } from '../../lib/stores/app.svelte';

  let { floating, en }: { floating: boolean; en: boolean } = $props();
  const hint = $derived(floating
    ? (en ? 'Drag the landscape to move' : '拖动湖景移动悬浮窗')
    : (en ? 'Drag out or click to pin above other apps' : '拖动湖景或点击此处，置顶到其他应用上方'));
  const closeLabel = $derived(en ? 'Close floating weather' : '收起天气悬浮窗');
  let start: { x: number; y: number; id: number } | null = null;
  let dragged = false;
  let busy = $state(false);

  function report(err: unknown) {
    appStore.pushToast('error', formatApiError(err));
  }

  async function detach(drag: boolean) {
    if (busy) return;
    busy = true;
    try {
      await api.openWeatherWindow(drag);
    } catch (err) {
      report(err);
    } finally {
      busy = false;
    }
  }

  function down(event: PointerEvent & { currentTarget: HTMLButtonElement }) {
    if (event.button !== 0 || !event.isPrimary) return;
    dragged = false;
    if (floating) {
      if (appStore.inTauri) void getCurrentWindow().startDragging().catch(report);
      return;
    }
    start = { x: event.clientX, y: event.clientY, id: event.pointerId };
    event.currentTarget.setPointerCapture(event.pointerId);
  }

  function move(event: PointerEvent & { currentTarget: HTMLButtonElement }) {
    if (!start || start.id !== event.pointerId || !(event.buttons & 1)) return;
    if (Math.hypot(event.clientX - start.x, event.clientY - start.y) < 6) return;
    dragged = true;
    start = null;
    event.currentTarget.releasePointerCapture(event.pointerId);
    void detach(true);
  }
</script>

<button class="handle" class:floating type="button" title={hint} aria-label={hint}
  tabindex={floating ? -1 : 0} disabled={busy}
  onpointerdown={down} onpointermove={move} onlostpointercapture={() => start = null}
  onclick={(event) => { if (!floating && (!dragged || !event.detail)) void detach(false); }}>
  <span class="chip">
    <GripVertical size={14} />
    {#if !floating}<Pin size={12} />{en ? 'Pin on top' : '拖出置顶'}{/if}
  </span>
</button>
{#if floating}
  <button class="close chip" type="button" title={closeLabel} aria-label={closeLabel}
    onclick={() => appStore.inTauri ? getCurrentWindow().close().catch(report) : window.close()}>
    <X size={15} strokeWidth={2.4} />
  </button>
{/if}

<style>
  .handle {
    position: absolute;
    inset: 0 0 var(--footer);
    width: 100%;
    cursor: grab;
    touch-action: none;
    z-index: 1;
  }
  .handle:active { cursor: grabbing; }
  .handle:disabled { cursor: progress; }
  .chip {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 4px;
    width: fit-content;
    position: absolute;
    left: var(--gutter);
    bottom: 8px;
    height: 25px;
    padding: 0 9px 0 5px;
    background: color-mix(in srgb, var(--bank) 86%, transparent);
    color: var(--paper);
    border: 1px solid color-mix(in srgb, var(--paper) 30%, transparent);
    border-radius: 6px;
    font-size: 11px;
    font-weight: 600;
    letter-spacing: .035em;
  }
  .floating .chip, .close { width: 28px; padding: 0; }
  .close { z-index: 2; left: calc(var(--gutter) + 32px); bottom: calc(var(--footer) + 8px); cursor: pointer; }
  .handle:focus-visible .chip, .handle:hover .chip, .close:hover { color: var(--bank); background: var(--paper); }
  .handle:focus-visible { outline: none; }
  @container (max-width: 249px) {
    .handle:not(.floating) .chip { width: 30px; padding: 0; font-size: 0; gap: 0; }
    .handle:not(.floating) .chip :global(svg:first-child) { display: none; }
  }
</style>
