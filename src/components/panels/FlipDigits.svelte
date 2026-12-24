<script lang="ts">
  import { prefersReducedMotion } from 'svelte/motion';
  import { glyphs } from './PixelDigits.svelte';

  let { digits, period }: { digits: string; period: string } = $props();
  let previous = $state('');
  let last = '';
  let colon = $state<HTMLSpanElement>();

  // Capture the old face before Svelte replaces the digits. A change mid-flip
  // restarts from the last requested time, without queuing intervening minutes.
  $effect.pre(() => {
    previous = prefersReducedMotion.current ? '' : last;
    last = digits;
  });

  // CSS keeps the one-second beat between clock updates. Realign the two dots
  // together on mount, minute boundaries and resume, without a JS seconds timer.
  export function syncBeat() {
    const beat = colon?.getAnimations()[0];
    if (beat) beat.currentTime = Date.now() % 1000;
  }
</script>

{#snippet glyph(digit: string)}
  <svg viewBox="0 0 16 30" fill="currentColor" shape-rendering="crispEdges">
    <path d={glyphs[digit]} fill-rule="evenodd" />
  </svg>
{/snippet}

<span class="mechanism" class:short={!!period} aria-hidden="true">
  {#if period}<span class="period">{period}</span>{/if}
  {#each [...digits] as digit, i}
    {#if digit === ':'}
      <span class="beat" bind:this={colon}></span>
    {:else}
      <span class="plate">
        <span class="half upper">{@render glyph(digit)}</span>
        <span class="half lower">{@render glyph(digit)}</span>
        {#if previous && previous[i] !== digit}
          {#key digit}
            <span class="half lower">{@render glyph(previous[i])}</span>
            <span class="leaf" onanimationend={() => previous = ''}>
              <span class="half upper">{@render glyph(previous[i])}</span>
              <span class="half lower back">{@render glyph(digit)}</span>
            </span>
          {/key}
        {/if}
        <span class="hinge"></span>
      </span>
    {/if}
  {/each}
</span>

<style>
  .mechanism {
    --edge: color-mix(in srgb, var(--bank) 64%, var(--past));
    --shade: color-mix(in srgb, var(--bank) 66%, black);
    display: flex;
    align-items: center;
    justify-content: center;
    gap: .085em;
    font-size: min(31cqw, 56px);
  }
  .short { font-size: min(26.5cqw, 54px); }
  .period {
    font-size: clamp(9px, 7.6cqw, 13px);
    line-height: 1.1;
    font-weight: 700;
    color: var(--paper);
    writing-mode: vertical-rl;
    text-orientation: upright;
    margin-right: .12em;
  }
  .plate {
    position: relative;
    width: .66em;
    height: 1em;
    perspective: 3.4em;
    background: var(--shade);
    border-radius: .082em;
    box-shadow: 0 0 0 1px var(--shade), 0 .04em var(--edge), 0 .08em var(--shade), 0 .11em .04em #0003;
  }
  .half {
    position: absolute;
    inset: 0 0 50%;
    border-radius: .075em .075em .025em .025em;
    background: linear-gradient(color-mix(in srgb, var(--paper) 17%, var(--bank)), color-mix(in srgb, var(--past) 13%, var(--bank)));
    box-shadow: inset 0 1px #ffffff30;
    overflow: hidden;
    backface-visibility: hidden;
  }
  .lower {
    inset: 50% 0 0;
    border-radius: .025em .025em .075em .075em;
    background: linear-gradient(color-mix(in srgb, var(--past) 8%, var(--bank)), color-mix(in srgb, var(--paper) 12%, var(--bank)));
    box-shadow: inset 0 -1px #ffffff17;
  }
  .half svg {
    position: absolute;
    width: 100%;
    left: 0;
    height: 154%;
    top: 23%;
  }
  .lower svg { top: -77%; }
  /* One hinged plate. Its front carries the old top and the back carries
     the new bottom. The stationary halves underneath stay in place. */
  .leaf {
    position: absolute;
    inset: 0 0 50%;
    transform-origin: center bottom;
    transform-style: preserve-3d;
    animation: fall 520ms both;
  }
  .leaf .half { inset: 0; }
  .back { transform: rotateX(180deg); }
  @keyframes fall {
    0% { transform: rotateX(0); animation-timing-function: cubic-bezier(.45,0,.85,.55); }
    46% { transform: rotateX(-90deg); animation-timing-function: cubic-bezier(.18,.44,.72,1); }
    81%, 100% { transform: rotateX(-180deg); }
    90% { transform: rotateX(-174deg); }
  }
  .hinge {
    position: absolute;
    inset: 50% 0 auto;
    z-index: 1;
    height: max(1px, .036em);
    transform: translateY(-50%);
    background: var(--shade);
    box-shadow: 0 1px #ffffff14;
  }
  .hinge::before, .hinge::after {
    content: '';
    position: absolute;
    width: max(1px, .058em);
    height: .14em;
    top: 50%;
    transform: translateY(-50%);
    background: var(--edge);
    box-shadow: 0 0 0 1px var(--shade);
  }
  .hinge::before { left: 0; }
  .hinge::after { right: 0; }
  .beat {
    display: grid;
    gap: .25em;
    padding: 0 .015em;
    animation: beat 1s steps(1, end) infinite;
  }
  .beat::before, .beat::after { content: ''; width: .115em; height: .115em; background: currentColor; }
  @keyframes beat { 0%, 100% { opacity: 1; } 50% { opacity: var(--dim, .23); } }
  @media (prefers-reduced-motion: reduce) {
    .beat { --dim: .68; }
  }
</style>
