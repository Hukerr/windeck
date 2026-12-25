<script lang="ts">
  import { appStore } from '../../lib/stores/app.svelte';
  import SeasonMark from '../SeasonMark.svelte';
  import { decorationFor } from '../../lib/seasonal';
  import { CalendarDays, ChevronLeft, ChevronRight, MoonStar, PartyPopper, RotateCcw, X } from 'lucide-svelte';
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

  type CalendarViewMode = 'month' | 'year';

  const WEEKDAYS = ['一', '二', '三', '四', '五', '六', '日'];
  const initialDate = new Date();

  let { size, title, palette, editing }: Props = $props();
  const now = $derived(appStore.today);
  let calendarDate = $state(new Date(initialDate.getFullYear(), initialDate.getMonth(), 1));
  let selectedDate = $state(new Date(initialDate.getFullYear(), initialDate.getMonth(), initialDate.getDate()));
  let calendarOpen = $state(false);
  let viewMode = $state<CalendarViewMode>('month');

  let summary = $derived(getCalendarSummary(now));
  let selectedSummary = $derived(getCalendarSummary(selectedDate));
  let monthGrid = $derived(getMonthGrid(calendarDate, now));
  let yearMonths = $derived(
    Array.from({ length: 12 }, (_, month) => new Date(calendarDate.getFullYear(), month, 1)),
  );
  const currentMonth = $derived(getMonthGrid(now, now));
  const selectedLook = $derived(decorationFor(selectedDate, appStore.settings.decorationMode));
  let isCompact = $derived(size === 'sm');

  function sameDate(left: Date, right: Date): boolean {
    return (
      left.getFullYear() === right.getFullYear() &&
      left.getMonth() === right.getMonth() &&
      left.getDate() === right.getDate()
    );
  }

  function monthLabel(date: Date): string {
    return `${date.getFullYear()}年${date.getMonth() + 1}月`;
  }

  function statusLabel(kind: CalendarHolidayKind | null, date = now): string {
    if (kind === 'rest') return '放假';
    if (kind === 'makeup') return '调休上班';
    if (kind === 'festival') return '节日';
    return date.getDay() === 0 || date.getDay() === 6 ? '周末' : '工作日';
  }

  function statusStyle(kind: CalendarHolidayKind | null): string {
    if (kind === 'rest') return 'bg-ok/15 text-ok';
    if (kind === 'makeup') return 'bg-warn/15 text-warn';
    if (kind === 'festival') return 'bg-accent-soft text-accent';
    return 'bg-panel-alt text-ink-subtle';
  }

  function cellTitle(cell: CalendarMonthDay): string {
    const date = `${cell.date.getFullYear()}年${cell.date.getMonth() + 1}月${cell.day}日`;
    const labels = [cell.festivalLabel, cell.holidayKind === 'rest' ? '放假' : cell.holidayKind === 'makeup' ? '调休上班' : '']
      .filter(Boolean)
      .join(' · ');
    return labels ? `${date} · ${labels}` : date;
  }

  function openCalendar(date = now): void {
    const today = new Date(date.getFullYear(), date.getMonth(), date.getDate());
    selectedDate = today;
    calendarDate = new Date(today.getFullYear(), today.getMonth(), 1);
    viewMode = 'month';
    calendarOpen = true;
  }

  function closeCalendar(): void {
    calendarOpen = false;
  }

  function moveMonth(offset: number): void {
    const next = new Date(calendarDate.getFullYear(), calendarDate.getMonth() + offset, 1);
    calendarDate = next;
    selectedDate = new Date(next.getFullYear(), next.getMonth(), 1);
  }

  function moveYear(offset: number): void {
    const next = new Date(calendarDate.getFullYear() + offset, calendarDate.getMonth(), 1);
    calendarDate = next;
    selectedDate = new Date(next.getFullYear(), next.getMonth(), 1);
  }

  function jumpToday(): void {
    const today = new Date(now.getFullYear(), now.getMonth(), now.getDate());
    calendarDate = new Date(today.getFullYear(), today.getMonth(), 1);
    selectedDate = today;
    viewMode = 'month';
  }

  function selectDate(date: Date): void {
    selectedDate = new Date(date.getFullYear(), date.getMonth(), date.getDate());
    calendarDate = new Date(date.getFullYear(), date.getMonth(), 1);
  }

  function selectMonth(month: Date): void {
    calendarDate = new Date(month.getFullYear(), month.getMonth(), 1);
    selectedDate = new Date(month.getFullYear(), month.getMonth(), 1);
    viewMode = 'month';
  }

  function dayClass(cell: CalendarMonthDay, mini = false): string {
    const selected = sameDate(cell.date, selectedDate);
    const base = mini ? 'h-7 rounded-md text-[9px]' : 'min-h-[62px] rounded-xl text-left';
    const monthColor = cell.isCurrentMonth ? 'text-ink-muted' : 'text-ink-subtle/35';
    const selectedStyle = selected ? 'ring-2 ring-accent/60 bg-accent-soft/45' : 'hover:border-border-strong hover:bg-panel-alt/70';
    return `${base} ${monthColor} ${selectedStyle}`;
  }
</script>

<svelte:window
  onkeydown={(event) => {
    if (calendarOpen && event.key === 'Escape') closeCalendar();
  }}
/>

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
    {#if appStore.decoration}
      <div class="ml-auto shrink-0 self-center"><SeasonMark motif={appStore.decoration.motif} size={isCompact ? 24 : 34} /></div>
    {/if}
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

  <div class="order-2 mt-auto flex flex-wrap items-center justify-between gap-2 border-t border-border pt-2.5">
    {#if !isCompact && summary.nextEvent}
      <div class="flex min-w-0 items-center gap-1.5 text-[10.5px]">
        <span class="shrink-0 text-ink-subtle">下个节日</span>
        <span class="truncate font-medium text-ink-muted">{summary.nextEvent.label}</span>
        <span class="shrink-0 text-ink-subtle">{summary.nextEvent.dateLabel}</span>
      </div>
    {:else}
      <span class="text-[10.5px] text-ink-subtle">查看整月与全年安排</span>
    {/if}
    <button
      type="button"
      onclick={() => !editing && openCalendar()}
      disabled={editing}
      class="inline-flex shrink-0 items-center gap-1 rounded-full bg-accent-soft px-2.5 py-1 text-[10.5px] font-medium text-accent transition-colors hover:bg-accent-soft/75 disabled:cursor-default disabled:opacity-55 cursor-pointer"
    >
      <CalendarDays size={11.5} />
      <span>{editing ? '编辑中' : '打开完整日历'}</span>
      <ChevronRight size={11} />
    </button>
  </div>

  {#if !isCompact}
    <div class:stretch={size === 'md'} class="mini-month">
      <div class="border-t border-border pt-2.5">
        <div class="mb-1.5 grid grid-cols-7 text-center text-[11px] text-ink-subtle">
          {#each WEEKDAYS as weekday}
            <span>{weekday}</span>
          {/each}
        </div>
        <div class="grid grid-cols-7 gap-y-1 text-center">
          {#each currentMonth as cell (cell.date.getTime())}
            <button type="button" disabled={editing} aria-label={cellTitle(cell)}
              onclick={() => openCalendar(cell.date)} title={cellTitle(cell)}
              class="relative mx-auto flex h-6 w-6 items-center justify-center rounded-full text-[12px] enabled:cursor-pointer hover:bg-accent-soft {cell.isCurrentMonth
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
            </button>
          {/each}
        </div>
      </div>
    </div>
  {/if}

  {#if editing}
    <div class="text-[10px] text-ink-subtle">编辑模式下可调整卡片尺寸与色调</div>
  {/if}
</div>

{#if calendarOpen}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div
    class="fixed inset-0 z-[60] flex items-center justify-center bg-black/55 p-3 backdrop-blur-sm sm:p-6"
    onclick={(event) => {
      if (event.target === event.currentTarget) closeCalendar();
    }}
  >
    <div
      class="dialog-in flex max-h-[92vh] w-full max-w-[1120px] flex-col overflow-hidden rounded-2xl border border-border-strong shadow-2xl"
      style="background-color: var(--bg-solid);"
      role="dialog"
      aria-modal="true"
      aria-label="完整日历"
    >
      <div class="flex flex-wrap items-center justify-between gap-3 border-b border-border px-4 py-3.5 sm:px-5">
        <div class="flex min-w-0 items-center gap-2.5">
          <span
            class="wd-mac-badge flex h-9 w-9 shrink-0 items-center justify-center rounded-[10px]"
            style="background:{palette.grad};color:{palette.ink};"
          >
            <CalendarDays size={17} />
          </span>
          <div class="min-w-0">
            <h3 class="truncate text-[15px] font-semibold text-ink">{title}</h3>
            <p class="truncate text-[11.5px] text-ink-subtle">公历 · 农历 · 节日与法定节假日</p>
          </div>
        </div>
        <div class="flex items-center gap-2">
          <div class="wd-seg inline-flex items-center rounded-lg p-0.5 text-[11.5px]" role="tablist" aria-label="日历视图">
            <button
              type="button"
              role="tab"
              aria-selected={viewMode === 'month'}
              onclick={() => (viewMode = 'month')}
              class="rounded-md px-2.5 py-1 font-medium cursor-pointer {viewMode === 'month'
                ? 'wd-seg-active text-ink'
                : 'text-ink-subtle hover:text-ink'}"
            >
              月视图
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={viewMode === 'year'}
              onclick={() => (viewMode = 'year')}
              class="rounded-md px-2.5 py-1 font-medium cursor-pointer {viewMode === 'year'
                ? 'wd-seg-active text-ink'
                : 'text-ink-subtle hover:text-ink'}"
            >
              年视图
            </button>
          </div>
          <button
            type="button"
            onclick={jumpToday}
            class="inline-flex items-center gap-1 rounded-full border border-border bg-panel-alt px-2.5 py-1 text-[11px] font-medium text-ink-muted hover:border-border-strong hover:text-ink cursor-pointer"
          >
            <RotateCcw size={11} />
            <span>今天</span>
          </button>
          <button
            type="button"
            onclick={closeCalendar}
            class="rounded-md p-1.5 text-ink-subtle hover:bg-panel-alt hover:text-ink cursor-pointer"
            aria-label="关闭完整日历"
          >
            <X size={16} />
          </button>
        </div>
      </div>

      <div class="flex items-center justify-between gap-3 border-b border-border bg-panel-alt/40 px-4 py-2.5 sm:px-5">
        <button
          type="button"
          onclick={() => (viewMode === 'month' ? moveMonth(-1) : moveYear(-1))}
          class="rounded-lg border border-border bg-panel px-2 py-1.5 text-ink-muted hover:border-border-strong hover:text-ink cursor-pointer"
          aria-label={viewMode === 'month' ? '上个月' : '上一年'}
        >
          <ChevronLeft size={15} />
        </button>
        <div class="text-center">
          <div class="text-[14px] font-semibold text-ink">
            {viewMode === 'month' ? monthLabel(calendarDate) : `${calendarDate.getFullYear()}年`}
          </div>
          <div class="text-[10.5px] text-ink-subtle">
            {viewMode === 'month' ? '点击日期查看农历和节日详情' : '全年月份总览，点击月份进入月视图'}
          </div>
        </div>
        <button
          type="button"
          onclick={() => (viewMode === 'month' ? moveMonth(1) : moveYear(1))}
          class="rounded-lg border border-border bg-panel px-2 py-1.5 text-ink-muted hover:border-border-strong hover:text-ink cursor-pointer"
          aria-label={viewMode === 'month' ? '下个月' : '下一年'}
        >
          <ChevronRight size={15} />
        </button>
      </div>

      <div class="min-h-0 overflow-y-auto p-3.5 sm:p-5">
        {#if viewMode === 'month'}
          <div class="grid grid-cols-1 gap-4 lg:grid-cols-[minmax(0,1fr)_250px]">
            <section class="min-w-0">
              <div class="mb-2 grid grid-cols-7 gap-1 text-center text-[11px] font-medium text-ink-subtle">
                {#each WEEKDAYS as weekday}
                  <span>{weekday}</span>
                {/each}
              </div>
              <div class="grid grid-cols-7 gap-1.5">
                {#each monthGrid as cell (cell.date.getTime())}
                  <button
                    type="button"
                    title={cellTitle(cell)}
                    aria-label={cellTitle(cell)}
                    onclick={() => selectDate(cell.date)}
                    class="group relative flex flex-col justify-between border p-1.5 transition-colors cursor-pointer {dayClass(cell)}"
                  >
                    <span class="flex items-center justify-between gap-1">
                      <span
                        class="flex h-6 min-w-6 items-center justify-center rounded-full px-1 text-[13px] font-semibold {cell.isToday
                          ? 'text-white'
                          : 'text-ink'}"
                        style={cell.isToday ? `background:${palette.solid};` : ''}
                      >
                        {cell.day}
                      </span>
                      {#if cell.holidayKind === 'rest'}
                        <span class="rounded-full bg-ok/15 px-1.5 py-0.5 text-[9px] text-ok">休</span>
                      {:else if cell.holidayKind === 'makeup'}
                        <span class="rounded-full bg-warn/15 px-1.5 py-0.5 text-[9px] text-warn">班</span>
                      {/if}
                    </span>
                    <span class="mt-1 truncate text-[10px] {cell.festivalLabel ? 'font-medium text-accent' : 'text-ink-subtle'}">
                      {cell.festivalLabel ?? cell.lunarLabel}
                    </span>
                  </button>
                {/each}
              </div>
              <div class="mt-3 flex flex-wrap items-center gap-x-4 gap-y-1.5 text-[10.5px] text-ink-subtle">
                <span class="inline-flex items-center gap-1"><i class="h-1.5 w-1.5 rounded-full bg-ok"></i>放假</span>
                <span class="inline-flex items-center gap-1"><i class="h-1.5 w-1.5 rounded-full bg-warn"></i>调休上班</span>
                <span class="inline-flex items-center gap-1"><i class="h-1.5 w-1.5 rounded-full bg-accent"></i>节日</span>
              </div>
            </section>

            <aside class="rounded-2xl border border-border bg-panel-alt/55 p-3.5">
              <div class="mb-3 flex items-center justify-between gap-2">
                <div class="flex items-center gap-2 text-[12px] font-semibold text-ink">
                  {#if selectedLook}<SeasonMark motif={selectedLook.motif} size={24} />{/if}
                  日期详情
                </div>
                <span class="rounded-full px-2 py-0.5 text-[10px] font-medium {statusStyle(selectedSummary.holiday?.kind ?? null)}">
                  {statusLabel(selectedSummary.holiday?.kind ?? null, selectedDate)}
                </span>
              </div>
              <div class="text-[28px] font-semibold leading-none tracking-[-0.05em] text-ink">
                {selectedSummary.day}
                <span class="ml-1 text-[13px] font-medium tracking-normal text-ink-muted">{monthLabel(selectedDate)}</span>
              </div>
              <div class="mt-1 text-[11px] text-ink-subtle">公历 · {selectedSummary.weekday}</div>
              <div class="mt-3 flex flex-wrap gap-1.5 text-[11px]">
                <span class="rounded-full border border-border bg-panel px-2 py-0.5 font-medium text-ink-muted">{selectedSummary.lunarLabel}</span>
                <span class="rounded-full border border-border bg-panel px-2 py-0.5 text-ink-subtle">{selectedSummary.lunarYearLabel}</span>
              </div>
              {#if selectedSummary.holiday}
                <div class="mt-3 rounded-xl border border-border bg-panel px-2.5 py-2">
                  <div class="flex items-center gap-1.5 text-[11.5px] font-medium text-ink">
                    {#if selectedSummary.holiday.kind === 'rest'}
                      <PartyPopper size={13} class="text-ok" />
                    {:else if selectedSummary.holiday.kind === 'makeup'}
                      <MoonStar size={13} class="text-warn" />
                    {:else}
                      <CalendarDays size={13} class="text-accent" />
                    {/if}
                    {selectedSummary.holiday.label}
                  </div>
                  <div class="mt-1 text-[10.5px] leading-relaxed text-ink-subtle">{selectedSummary.holiday.detail}</div>
                </div>
              {:else if selectedSummary.festivals.length > 0}
                <div class="mt-3 rounded-xl border border-border bg-panel px-2.5 py-2 text-[11px] text-ink-muted">
                  <div class="flex items-center gap-1.5 font-medium text-ink"><PartyPopper size={13} class="text-accent" />节日提醒</div>
                  <div class="mt-1">{selectedSummary.festivals.join(' · ')}</div>
                </div>
              {:else}
                <div class="mt-3 rounded-xl border border-dashed border-border px-2.5 py-2 text-[10.5px] text-ink-subtle">这一天没有记录节日或法定假期。</div>
              {/if}
              {#if sameDate(selectedDate, now)}
                <div class="mt-3 inline-flex items-center gap-1.5 text-[10.5px] font-medium text-accent">
                  <CalendarDays size={12} />今天
                </div>
              {/if}
            </aside>
          </div>
        {:else}
          <div class="grid grid-cols-1 gap-3 sm:grid-cols-2 xl:grid-cols-3">
            {#each yearMonths as month (month.getMonth())}
              {@const miniGrid = getMonthGrid(month, now)}
              <div class="rounded-2xl border border-border bg-panel-alt/45 p-2.5 {month.getMonth() === calendarDate.getMonth() ? 'ring-1 ring-accent/50' : ''}">
                <button
                  type="button"
                  onclick={() => selectMonth(month)}
                  class="mb-2 flex w-full items-center justify-between gap-2 rounded-lg px-1.5 py-1 text-left hover:bg-panel cursor-pointer"
                >
                  <span class="text-[12px] font-semibold text-ink">{month.getMonth() + 1}月</span>
                  {#if month.getMonth() === now.getMonth() && month.getFullYear() === now.getFullYear()}
                    <span class="rounded-full bg-accent-soft px-1.5 py-0.5 text-[9.5px] text-accent">本月</span>
                  {/if}
                </button>
                <div class="mb-1 grid grid-cols-7 text-center text-[8.5px] text-ink-subtle">
                  {#each WEEKDAYS as weekday}
                    <span>{weekday}</span>
                  {/each}
                </div>
                <div class="grid grid-cols-7 gap-0.5">
                  {#each miniGrid as cell (cell.date.getTime())}
                    <button
                      type="button"
                      title={cellTitle(cell)}
                      aria-label={cellTitle(cell)}
                      onclick={() => {
                        selectDate(cell.date);
                        viewMode = 'month';
                      }}
                      class="relative flex flex-col items-center justify-center border border-transparent {dayClass(cell, true)} cursor-pointer"
                    >
                      <span
                        class="flex h-5 min-w-5 items-center justify-center rounded-full px-0.5 text-[10px] {cell.isToday
                          ? 'font-semibold text-white'
                          : 'text-ink-muted'}"
                        style={cell.isToday ? `background:${palette.solid};` : ''}
                      >
                        {cell.day}
                      </span>
                      <span class="max-w-full truncate text-[7.5px] leading-3 {cell.festivalLabel ? 'text-accent' : 'text-ink-subtle/80'}">
                        {cell.festivalLabel ?? cell.lunarLabel}
                      </span>
                      {#if cell.holidayKind === 'rest'}
                        <i class="absolute right-0.5 top-0.5 h-1 w-1 rounded-full bg-ok"></i>
                      {:else if cell.holidayKind === 'makeup'}
                        <i class="absolute right-0.5 top-0.5 h-1 w-1 rounded-full bg-warn"></i>
                      {/if}
                    </button>
                  {/each}
                </div>
              </div>
            {/each}
          </div>
        {/if}
      </div>
    </div>
  </div>
{/if}

<style>
  /* If a taller neighbouring widget stretches the row, use the spare room for this month. */
  .mini-month.stretch {
    container-type: size;
    order: 1;
    flex: 1 0 0;
    min-height: 0;
    margin-top: -.75rem;
  }
  .mini-month.stretch > div { display: none; }
  @container (height >= 220px) {
    .mini-month.stretch > div { display: block; margin-top: .75rem; }
  }
</style>
