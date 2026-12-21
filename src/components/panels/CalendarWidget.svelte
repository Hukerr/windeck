<script lang="ts">
  import { onMount } from 'svelte';
  import { CalendarDays, ChevronRight, MoonStar, PartyPopper } from 'lucide-svelte';
  import {
    getCalendarSummary,
    getMonthGrid,
    type CalendarHolidayKind,
    type CalendarMonthDay,
  } from '../../lib/calendar';
  import type { DashboardWidgetSize } from '../../lib/types';

  interface Palette {
    grad: string;
    solid: string;
    soft: string;
    ink: string;
  }

  interface Props {
    size: DashboardWidgetSize;
    title: string;
    palette: Palette;
    editing: boolean;
  }

  let { size, title, palette, editing }: Props = $props();
  let now = $state(new Date());

  onMount(() => {
    const timer = window.setInterval(() => {
      now = new Date();
    }, 60_000);
    return () => window.clearInterval(timer);
  });

  let summary = $derived(getCalendarSummary(now));
  let monthGrid = $derived(getMonthGrid(now));
  let isWide = $derived(size === 'lg');
  let isCompact = $derived(size === 'sm');
  let isWeekend = $derived(now.getDay() === 0 || now.getDay() === 6);

  function statusLabel(kind: CalendarHolidayKind | null): string {
    if (kind === 'rest') return '放假';
    if (kind === 'makeup') return '调休上班';
    if (kind === 'festival') return '节日';
    return isWeekend ? '周末' : '工作日';
  }

  function statusStyle(kind: CalendarHolidayKind | null): string {
    if (kind === 'rest') return 'bg-ok/15 text-ok';
    if (kind === 'makeup') return 'bg-warn/15 text-warn';
    if (kind === 'festival') return 'bg-accent-soft text-accent';
    return 'bg-panel-alt text-ink-subtle';
  }

  function cellTitle(cell: CalendarMonthDay): string {
    const date = `${cell.date.getFullYear()}年${cell.date.getMonth() + 1}月${cell.day}日`;
    return cell.festivalLabel ? `${date} · ${cell.festivalLabel}` : date;
  }
</script>

<div class="flex flex-1 flex-col gap-3 p-3.5 sm:px-4">
  <div class="flex items-center justify-between gap-2">
    <div class="flex min-w-0 items-center gap-2">
      <span
        class="wd-mac-badge flex h-7 w-7 shrink-0 items-center justify-center rounded-[8px]"
        style="background:{palette.grad};color:{palette.ink};"
      >
        <CalendarDays size={13.5} />
      </span>
      <div class="min-w-0">
        <div class="truncate text-[13px] font-semibold text-ink">{title}</div>
        <div class="truncate text-[10.5px] text-ink-subtle">{summary.weekday}</div>
      </div>
    </div>
    <span class="shrink-0 rounded-full px-2 py-0.5 text-[10.5px] font-medium {statusStyle(summary.holiday?.kind ?? null)}">
      {statusLabel(summary.holiday?.kind ?? null)}
    </span>
  </div>

  <div class="flex items-end gap-3">
    <div class="shrink-0 text-[42px] font-semibold leading-none tracking-[-0.06em] text-ink">
      {summary.day}
    </div>
    <div class="min-w-0 pb-0.5">
      <div class="truncate text-[12px] font-medium text-ink-muted">
        {summary.year}年{summary.month}月
      </div>
      <div class="truncate text-[11px] text-ink-subtle">公历 · {summary.gregorianLabel} · {summary.weekday}</div>
    </div>
  </div>

  <div class="flex flex-wrap items-center gap-1.5 text-[11.5px]">
    <span class="rounded-full border border-border bg-panel-alt px-2 py-0.5 font-medium text-ink-muted">
      {summary.lunarLabel}
    </span>
    <span class="rounded-full border border-border bg-panel-alt px-2 py-0.5 text-ink-subtle">
      {summary.lunarYearLabel}
    </span>
  </div>

  {#if summary.holiday}
    <div class="flex items-start gap-2 rounded-xl border border-border bg-panel-alt/70 px-2.5 py-2">
      {#if summary.holiday.kind === 'rest'}
        <PartyPopper size={14} class="mt-0.5 shrink-0 text-ok" />
      {:else if summary.holiday.kind === 'makeup'}
        <MoonStar size={14} class="mt-0.5 shrink-0 text-warn" />
      {:else}
        <CalendarDays size={14} class="mt-0.5 shrink-0 text-accent" />
      {/if}
      <div class="min-w-0">
        <div class="truncate text-[11.5px] font-medium text-ink">{summary.holiday.label}</div>
        <div class="truncate text-[10.5px] text-ink-subtle">{summary.holiday.detail}</div>
      </div>
    </div>
  {:else if summary.festivals.length > 0}
    <div class="flex items-center gap-2 rounded-xl border border-border bg-panel-alt/70 px-2.5 py-2 text-[11.5px] text-ink-muted">
      <PartyPopper size={14} class="shrink-0 text-accent" />
      <span class="truncate">{summary.festivals.join(' · ')}</span>
    </div>
  {:else if !isCompact}
    <div class="flex items-center gap-2 rounded-xl border border-dashed border-border px-2.5 py-2 text-[11px] text-ink-subtle">
      <CalendarDays size={13} class="shrink-0" />
      <span>今天没有特别节日</span>
    </div>
  {/if}

  {#if isWide}
    <div class="mt-auto border-t border-border pt-2.5">
      <div class="mb-1.5 grid grid-cols-7 text-center text-[9.5px] text-ink-subtle">
        {#each ['一', '二', '三', '四', '五', '六', '日'] as weekday}
          <span>{weekday}</span>
        {/each}
      </div>
      <div class="grid grid-cols-7 gap-y-1 text-center">
        {#each monthGrid as cell (cell.date.getTime())}
          <span
            title={cellTitle(cell)}
            class="relative mx-auto flex h-6 w-6 items-center justify-center rounded-full text-[10.5px] {cell.isCurrentMonth
              ? 'text-ink-muted'
              : 'text-ink-subtle/40'} {cell.isToday ? 'font-semibold text-white' : ''}"
            style={cell.isToday ? `background:${palette.solid};` : ''}
          >
            {cell.day}
            {#if !cell.isToday && cell.holidayKind === 'rest'}
              <i class="absolute bottom-0 h-1 w-1 rounded-full bg-ok"></i>
            {:else if !cell.isToday && cell.holidayKind === 'makeup'}
              <i class="absolute bottom-0 h-1 w-1 rounded-full bg-warn"></i>
            {:else if !cell.isToday && cell.festivalLabel}
              <i class="absolute bottom-0 h-1 w-1 rounded-full bg-accent"></i>
            {/if}
          </span>
        {/each}
      </div>
    </div>
  {:else if !isCompact && summary.nextEvent}
    <div class="mt-auto flex items-center justify-between gap-2 border-t border-border pt-2.5 text-[10.5px]">
      <span class="text-ink-subtle">下个节日</span>
      <span class="inline-flex min-w-0 items-center gap-1 font-medium text-ink-muted">
        <span class="truncate">{summary.nextEvent.label}</span>
        <span class="shrink-0 text-ink-subtle">{summary.nextEvent.dateLabel}</span>
        <ChevronRight size={11} class="shrink-0 text-ink-subtle" />
      </span>
    </div>
  {/if}

  {#if editing}
    <div class="text-[10px] text-ink-subtle">编辑模式下可调整卡片尺寸与色调</div>
  {/if}
</div>
