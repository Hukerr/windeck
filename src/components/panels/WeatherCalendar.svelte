<script lang="ts">
  import { onMount, tick, untrack } from 'svelte';
  import { getCalendarSummary, getClockCalendar, getMonthGrid, shiftCalendarMonth, type CalendarMonthDay } from '../../lib/calendar';
  import PixelDigits from './PixelDigits.svelte';

  let { now, en, lake, onClose }: {
    now: Date;
    en: boolean;
    lake: HTMLCanvasElement;
    onClose: () => void;
  } = $props();
  let dialog: HTMLDialogElement;
  let panorama: HTMLCanvasElement;
  let selected = $state.raw(untrack(() => now));
  let yearly = $state(false);
  const t = (zh: string, english: string) => en ? english : zh;
  const year = $derived(selected.getFullYear());
  const month = $derived(selected.getMonth());
  const today = $derived(new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime());
  const days = $derived(yearly ? [] : getMonthGrid(new Date(year, month, 1), new Date(today), en));
  const months = $derived(yearly ? Array.from({ length: 12 }, (_, i) => getMonthGrid(new Date(year, i, 1), new Date(today))) : []);
  const calendar = $derived(getClockCalendar(selected, en));
  const info = $derived(getCalendarSummary(selected));
  const weekdays = $derived(en ? ['Mo', 'Tu', 'We', 'Th', 'Fr', 'Sa', 'Su'] : [...'一二三四五六日']);
  const monthName = (i: number) => en ? new Date(year, i, 1).toLocaleDateString('en-US', { month: 'short' }) : `${i + 1}月`;
  const festivals: Record<string, string> = {
    元旦: 'New Year', 情人节: 'Valentine’s Day', 妇女节: 'Women’s Day', 植树节: 'Arbor Day', 愚人节: 'April Fools’ Day',
    劳动节: 'Labor Day', 青年节: 'Youth Day', 儿童节: 'Children’s Day', 建党节: 'CPC Founding Day', 建军节: 'Army Day',
    教师节: 'Teachers’ Day', 国庆节: 'National Day', 万圣节: 'Halloween', 平安夜: 'Christmas Eve', 圣诞节: 'Christmas',
    春节: 'Lunar New Year', 元宵节: 'Lantern Festival', 龙抬头: 'Longtaitou', 端午节: 'Dragon Boat Festival', 七夕: 'Qixi',
    中元节: 'Ghost Festival', 中秋节: 'Mid-Autumn', 重阳节: 'Double Ninth', 腊八节: 'Laba', 小年: 'Little New Year',
    母亲节: 'Mother’s Day', 父亲节: 'Father’s Day', 感恩节: 'Thanksgiving', 除夕: 'Lunar New Year’s Eve', 清明节: 'Qingming',
  };
  const translate = (name: string) => en ? name.split('·').map(s => festivals[s.trim()] ?? s).join(' · ') : name;
  const event = $derived.by(() => {
    const holiday = info.holiday;
    const names = info.festivals.map(translate);
    if (holiday?.kind === 'rest') {
      if (!names.length) names.push(translate(holiday.label));
      names.push(t('放假', 'Day off'));
    }
    if (holiday?.kind === 'makeup') names.push(t('调休上班', 'Make-up workday'));
    if (names.length) return names.join(' · ');
    const next = info.nextEvent;
    return next ? t(`距${next.label}还有 ${next.daysAway} 天`, `${translate(next.label)} in ${next.daysAway}d`) : '';
  });

  function dayLabel(cell: CalendarMonthDay) {
    const note = cell.holidayKind === 'rest' ? t('放假', 'Day off') : cell.holidayKind === 'makeup' ? t('调休上班', 'Make-up workday') : '';
    return [cell.date.toLocaleDateString(en ? 'en-US' : 'zh-CN'), en && cell.lunarLabel ? `Lunar ${cell.lunarLabel}` : cell.lunarLabel, cell.festivalLabel && translate(cell.festivalLabel), note].filter(Boolean).join(' · ');
  }

  function close() {
    // WebView2 may defer the native close event while a window is hidden.
    // Reset the trigger in the same turn so the second date click can reopen it.
    dialog.close();
    onClose();
  }

  function move(step: number) {
    selected = shiftCalendarMonth(selected, step * (yearly ? 12 : 1));
  }

  async function selectMonth(index: number) {
    selected = shiftCalendarMonth(selected, index - month);
    yearly = false;
    await tick();
    focusSelection();
  }

  function focusSelection() {
    dialog.querySelector<HTMLButtonElement>('button[aria-pressed="true"].selected')?.focus({ preventScroll: true });
  }

  async function navigate(e: KeyboardEvent) {
    if (e.altKey || e.ctrlKey || e.metaKey) return;
    const offsets: Record<string, number> = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: yearly ? -3 : -7, ArrowDown: yearly ? 3 : 7 };
    if (e.key === 'PageUp' || e.key === 'PageDown') move(e.key === 'PageUp' ? -1 : 1);
    else if (Object.hasOwn(offsets, e.key)) {
      if (yearly) selected = shiftCalendarMonth(selected, offsets[e.key]);
      else selected = new Date(year, month, selected.getDate() + offsets[e.key]);
    } else return;
    e.preventDefault();
    await tick();
    focusSelection();
  }

  onMount(() => {
    // Take one frame of this card's lake for the header. No second animation or forecast request.
    panorama.width = lake.width;
    panorama.height = lake.height;
    panorama.getContext('2d')?.drawImage(lake, 0, 0);
    dialog.showModal();
    focusSelection();
  });
</script>

<dialog class="weather-calendar" bind:this={dialog} oncancel={e => { e.preventDefault(); close(); }} aria-label={t('像素日历', 'Pixel calendar')}
  onkeydown={navigate} onclick={e => { if (e.target === dialog) close(); }}>
  <div class="page">
    <header>
      <canvas bind:this={panorama} aria-hidden="true"></canvas>
      <h2 aria-live="polite" aria-label={yearly ? `${year}` : `${year} ${monthName(month)}`}>
        <PixelDigits value={String(year)} />{#if !en}<span>年</span>{/if}
        {#if !yearly}
          {#if en}<span>/</span>{/if}<PixelDigits value={String(month + 1).padStart(2, '0')} />{#if !en}<span>月</span>{/if}
        {/if}
      </h2>
      <button type="button" class="dismiss" aria-label={t('关闭日历', 'Close calendar')} onclick={close}>
        <svg aria-hidden="true" viewBox="0 0 11 11"><path d="M0 0h2v1h1v1h1v1h1v1h1V3h1V2h1V1h1V0h2v2h-1v1H9v1H8v1H7v1h1v1h1v1h1v1h1v2H9v-1H8V9H7V8H6V7H5v1H4v1H3v1H2v1H0V9h1V8h1V7h1V6h1V5H3V4H2V3H1V2H0Z" /></svg>
      </button>
    </header>
    <div class="tools">
      <button type="button" aria-label={yearly ? t('上一年', 'Previous year') : t('上个月', 'Previous month')} onclick={() => move(-1)}>
        <svg aria-hidden="true" viewBox="0 0 9 12"><path d="M5 0h3v2H6v2H4v1H2v2h2v1h2v2h2v2H5v-2H3V8H1V7H0V5h1V4h2V2h2Z" /></svg>
      </button>
      <button type="button" onclick={() => { selected = now; yearly = false; }}>{t('今天', 'Today')}</button>
      <button type="button" aria-label={yearly ? t('下一年', 'Next year') : t('下个月', 'Next month')} onclick={() => move(1)}>
        <svg aria-hidden="true" viewBox="0 0 9 12" style="transform:scaleX(-1)"><path d="M5 0h3v2H6v2H4v1H2v2h2v1h2v2h2v2H5v-2H3V8H1V7H0V5h1V4h2V2h2Z" /></svg>
      </button>
      <button class="mode" type="button" aria-pressed={!yearly} onclick={() => yearly = false}>{t('月历', 'Month')}</button>
      <button type="button" aria-pressed={yearly} onclick={() => yearly = true}>{t('年历', 'Year')}</button>
    </div>
    {#if yearly}
      <div class="year-grid">
        {#each months as cells, index}
          <button type="button" class="mini" class:selected={index === month} aria-pressed={index === month}
            tabindex={index === month ? 0 : -1} onclick={() => selectMonth(index)}>
            {monthName(index)}
            <span class="dots" aria-hidden="true">
              {#each cells as cell}
                <i class:outside={!cell.isCurrentMonth} class:today={cell.isToday} class={cell.holidayKind ?? ''}></i>
              {/each}
            </span>
          </button>
        {/each}
      </div>
    {:else}
      <div class="month-grid">
        {#each weekdays as name}<span class="weekday">{name}</span>{/each}
        {#each days as cell}
          {@const chosen = cell.isCurrentMonth && cell.day === selected.getDate()}
          {@const label = dayLabel(cell)}
          <button class="day" class:outside={!cell.isCurrentMonth} class:today={cell.isToday} class:selected={chosen}
            aria-label={label} title={label} type="button" aria-pressed={chosen} aria-current={cell.isToday ? 'date' : undefined}
            tabindex={chosen ? 0 : -1} onclick={() => selected = cell.date}>
            <PixelDigits value={String(cell.day)} />
            <small class:festival={cell.festivalLabel}>{cell.festivalLabel && !en ? cell.festivalLabel : cell.lunarLabel}</small>
            {#if cell.holidayKind === 'rest'}<em class="rest">{t('休', 'H')}</em>
            {:else if cell.holidayKind === 'makeup'}<em class="makeup">{t('班', 'W')}</em>{/if}
          </button>
        {/each}
      </div>
    {/if}
    <footer aria-live="polite">
      <div><strong>{calendar.solar} {calendar.weekday}</strong><span>{event}</span></div>
      <div class="moon">
        <svg viewBox="0 0 12 12" aria-hidden="true"><path d="M4 0h3v1H5v2H4v4h1v1h2v1h3V8h2v1h-1v1h-1v1H8v1H4v-1H2v-1H1V8H0V4h1V2h1V1h2Z"/></svg>
        {calendar.moon}{#if !en && info.lunar.zodiac}{' · '}{info.lunar.zodiac}年{/if}
      </div>
    </footer>
  </div>
</dialog>

<style>
  .weather-calendar {
    --soft: color-mix(in srgb, var(--paper) 67%, var(--past));
    --line: color-mix(in srgb, var(--past) 42%, var(--bank));
    --tile: color-mix(in srgb, var(--bank) 86%, var(--past));
    --edge: polygon(0 5px, 3px 5px, 3px 3px, 5px 3px, 5px 0, calc(100% - 5px) 0, calc(100% - 5px) 3px, calc(100% - 3px) 3px, calc(100% - 3px) 5px, 100% 5px, 100% calc(100% - 5px), calc(100% - 3px) calc(100% - 5px), calc(100% - 3px) calc(100% - 3px), calc(100% - 5px) calc(100% - 3px), calc(100% - 5px) 100%, 5px 100%, 5px calc(100% - 3px), 3px calc(100% - 3px), 3px calc(100% - 5px), 0 calc(100% - 5px));
    width: min(472px, 96vw);
    max-width: none;
    max-height: none;
    margin: auto;
    border: 0;
    background: var(--line);
    color: var(--paper);
    font-size: 13px;
    font-weight: 600;
    line-height: 1.2;
    padding: 2px;
    clip-path: var(--edge);
  }
  .weather-calendar::backdrop { background: #030b1c99; }
  .page {
    display: grid;
    grid-template-rows: auto auto minmax(0, 1fr) auto;
    height: min(566px, 96vh, 123vw);
    min-height: 340px;
    background: var(--bank);
    clip-path: var(--edge);
  }
  header, .tools, h2, footer div { display: flex; align-items: center; }
  header { height: 84px; position: relative; isolation: isolate; padding-inline: 20px 14px; justify-content: space-between; }
  header canvas { position: absolute; inset: 0; z-index: -2; width: 100%; height: 100%; image-rendering: pixelated; object-fit: cover; object-position: center 65%; }
  header::before { content: ''; position: absolute; inset: 0; z-index: -1; background: linear-gradient(100deg, #081124b0, transparent 77%); }
  h2 { --digit-size: 32px; align-items: baseline; gap: 6px; font-size: 16px; text-shadow: 1px 2px 0 var(--bank); }
  h2 span { margin-right: 4px; }
  button { cursor: pointer; color: inherit; clip-path: var(--edge); }
  button:focus-visible { outline: 2px dashed currentColor; outline-offset: -3px; }
  svg { width: 13px; height: 13px; fill: currentColor; shape-rendering: crispEdges; }
  .dismiss, .tools button { display: grid; place-items: center; background: var(--tile); height: 31px; min-width: 33px; padding: 0 10px; box-shadow: inset 0 -2px #0003; }
  .dismiss { background: #091326ba; }
  .tools { gap: 4px; margin: 10px 14px 6px; }
  .mode { margin-left: auto; }
  .tools [aria-pressed=true], .selected { background: var(--paper); color: var(--bank); }
  button:hover:not([aria-pressed=true]) { background: var(--line); opacity: 1; }
  .month-grid, .year-grid { display: grid; padding: 0 12px 8px; gap: 3px; }
  .month-grid { grid-template-columns: repeat(7, minmax(0, 1fr)); grid-template-rows: 26px repeat(6, minmax(0, 1fr)); }
  .weekday { align-self: center; text-align: center; color: var(--soft); font-size: 12px; }
  .weekday:nth-child(n+6) { color: #ffb694; }
  .day { position: relative; display: flex; flex-direction: column; gap: 2px; justify-content: center; align-items: center; }
  .day { --digit-size: 17px; --roll-duration: 0s; font-variant-numeric: tabular-nums; }
  .day small { font-size: 11px; line-height: 1; color: var(--soft); }
  .day small.festival { color: #ffce80; }
  .day.selected :global(.digits) { filter: none; }
  .day.selected small { color: inherit; }
  .outside { opacity: .38; }
  .day.today:not(.selected) { box-shadow: inset 0 0 0 2px var(--past); }
  .day em { position: absolute; top: 2px; right: 3px; font-size: 10px; font-weight: bold; font-style: normal; }
  .rest { color: #86edc6; }
  .makeup { color: #ffac8b; }
  .selected .rest { color: #146557; }
  .selected .makeup { color: #9b3a17; }
  .year-grid { grid-template: repeat(4, 1fr) / repeat(3, 1fr); gap: 6px; padding-top: 6px; }
  .mini { display: flex; align-items: center; justify-content: center; gap: 10px; }
  .mini:not(.selected) { background: var(--tile); }
  .dots { display: grid; grid-template-columns: repeat(7, 5px); gap: 2px; }
  .dots i { background: currentColor; aspect-ratio: 1; opacity: .55; }
  .dots .outside { visibility: hidden; }
  .dots .festival { background: #ffbd68; opacity: 1; }
  .dots .rest, .dots .makeup { opacity: 1; }
  .dots .today { background: currentColor; opacity: 1; outline: 1px solid currentColor; }
  footer { margin: 0 15px; border-top: 2px dashed var(--line); padding: 12px 0; }
  footer div { gap: 6px; justify-content: space-between; }
  footer span { color: #ffce80; font-size: 12px; text-align: right; }
  .moon { margin-top: 6px; justify-content: flex-start; font-size: 12px; font-weight: 500; color: var(--soft); }
  @media (max-height: 535px), (max-width: 420px) {
    .weather-calendar { font-size: 12px; }
    header { height: 54px; padding-inline: 13px 9px; }
    h2 { --digit-size: 24px; font-size: 13px; gap: 4px; }
    .tools { margin: 6px 8px 2px; }
    .dismiss, .tools button { height: 26px; min-width: 27px; padding-inline: 7px; }
    .month-grid, .year-grid { padding-inline: 6px; padding-bottom: 5px; gap: 2px; }
    .month-grid { grid-template-rows: 21px repeat(6, minmax(0, 1fr)); }
    .day { --digit-size: 13px; }
    .day small { font-size: 10px; }
    .day em { font-size: 9px; right: 1px; top: 1px; }
    .mini { gap: 5px; font-size: 11px; }
    .dots { grid-template-columns: repeat(7, 4px); gap: 1px; }
    footer { padding: 7px 0; margin-inline: 10px; }
    footer span, .moon { font-size: 11px; }
    .moon { margin-top: 4px; }
  }
</style>
