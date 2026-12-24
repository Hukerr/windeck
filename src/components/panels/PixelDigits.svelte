<script module lang="ts">
  // Shared 16 × 30 pixel forms for the temperature, calendar and mechanical clock.
  export const glyphs: Record<string, string> = {
    '0': 'M4 0H12V1H14V3H15V4H16V26H15V27H14V29H12V30H4V29H2V27H1V26H0V4H1V3H2V1H4Z M5 4H11V5H12V25H11V26H5V25H4V5H5Z',
    '1': 'M7 0H9V1H10V26H15V27H16V29H15V30H1V29H0V27H1V26H6V7H4V6H3V4H4V3H5V2H6V1H7Z',
    '2': 'M4 0H12V1H14V2H15V4H16V12H15V14H14V15H12V16H10V17H7V18H5V19H4V26H15V27H16V29H15V30H1V29H0V18H1V16H2V15H4V14H6V13H9V12H11V11H12V5H11V4H5V5H4V8H3V9H1V8H0V4H1V2H2V1H4Z',
    '3': 'M4 0H12V1H14V2H15V4H16V12H15V14H14V16H15V18H16V26H15V28H14V29H12V30H4V29H2V28H1V26H0V23H1V22H3V23H4V25H5V26H11V25H12V18H11V17H6V16H5V14H6V13H11V12H12V5H11V4H5V5H4V7H3V8H1V7H0V4H1V2H2V1H4Z',
    '4': 'M10 0H13V1H14V19H15V20H16V22H15V23H14V29H13V30H11V29H10V23H1V22H0V18H1V16H2V14H3V12H4V10H5V8H6V6H7V4H8V2H9V1H10Z M10 9H9V11H8V13H7V15H6V17H5V19H10Z',
    '5': 'M1 0H15V1H16V3H15V4H4V12H12V13H14V14H15V16H16V26H15V28H14V29H12V30H4V29H2V28H1V26H0V23H1V22H3V23H4V25H5V26H11V25H12V17H11V16H1V15H0V1H1Z',
    '6': 'M4 0H12V1H14V2H15V4H16V7H15V8H13V7H12V5H11V4H5V5H4V12H12V13H14V14H15V16H16V26H15V28H14V29H12V30H4V29H2V28H1V26H0V4H1V2H2V1H4Z M4 16H11V17H12V25H11V26H5V25H4Z',
    '7': 'M1 0H15V1H16V10H15V13H14V16H13V19H12V22H11V25H10V28H9V30H6V29H5V27H6V24H7V21H8V18H9V15H10V12H11V9H12V4H4V6H3V7H1V6H0V1H1Z',
    '8': 'M4 0H12V1H14V2H15V4H16V12H15V14H14V16H15V18H16V26H15V28H14V29H12V30H4V29H2V28H1V26H0V18H1V16H2V14H1V12H0V4H1V2H2V1H4Z M5 4H11V5H12V12H11V13H5V12H4V5H5Z M5 17H11V18H12V25H11V26H5V25H4V18H5Z',
    '9': 'M4 0H12V1H14V2H15V4H16V26H15V28H14V29H12V30H4V29H2V28H1V26H0V23H1V22H3V23H4V25H5V26H11V25H12V18H4V17H2V16H1V14H0V4H1V2H2V1H4Z M5 4H11V5H12V14H5V13H4V5H5Z',
    '-': 'M1 13H9V14H10V16H9V17H1V16H0V14H1Z',
    ':': 'M3 6H7V10H3Z M3 20H7V24H3Z',
  };
</script>

<script lang="ts">
  let { value }: { value: number | string } = $props();
  const clock = $derived(typeof value === 'string');
</script>

<div class="digits" class:clock class:negative={typeof value === 'number' && value <= -10} aria-hidden="true">
  {#each [...String(value)] as digit}
    {@const narrow = digit === '-' || digit === ':'}
    <div class="slot" class:narrow>
      {#key digit}
        <svg viewBox="0 0 {narrow ? 10 : 16} 30" fill="currentColor" shape-rendering="crispEdges">
          <path d={glyphs[digit]} fill-rule="evenodd" />
        </svg>
      {/key}
    </div>
  {/each}
  {#if !clock}
    <svg class="degree" viewBox="0 0 12 12" fill="currentColor" shape-rendering="crispEdges">
      <path fill-rule="evenodd" d="M3 0h6v1h2v2h1v6h-1v2H9v1H3v-1H1V9H0V3h1V1h2z M4 3v1H3v4h1v1h4V8h1V4H8V3z" />
    </svg>
  {/if}
</div>

<style>
  .digits { display: flex; justify-content: flex-end; gap: .085em; font-size: min(21.6cqw, 102px); filter: drop-shadow(.035em .035em var(--bank)); }
  .digits.negative { font-size: min(19cqw, 98px); }
  .slot { width: .533em; height: 1em; overflow: hidden; }
  .slot.narrow { width: .333em; }
  .clock { font-size: var(--digit-size, clamp(21px, 10.5cqw, 46px)); filter: drop-shadow(2px 2px #0004); }
  .slot svg { width: 100%; height: 100%; }
  .degree { width: .345em; height: .345em; }
  @media (prefers-reduced-motion: no-preference) {
    .slot svg { animation: roll var(--roll-duration, .18s) steps(8, end) both; }
    @keyframes roll { from { transform: translateY(-100%); } to { transform: translateY(0); } }
  }
</style>
