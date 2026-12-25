<script lang="ts">
  import { onMount } from 'svelte';
  import { api } from '../lib/api';
  import { glassTints, watchLocalDay } from '../lib/seasonal';
  import { appStore } from '../lib/stores/app.svelte';

  onMount(() => watchLocalDay(date => {
    appStore.today = date;
    if (appStore.inTauri) {
      const localDate = [date.getFullYear(), date.getMonth() + 1, date.getDate()].map(n => String(n).padStart(2, '0')).join('-');
      void api.syncGlassTints(localDate, glassTints(date)).catch(() => { /* The native monitor has a seasonal fallback. */ });
    }
  }));

  // Put tokens on the document so dialogs portaled outside the window shell inherit them too.
  $effect(() => {
    const look = appStore.decoration;
    if (!look) return;
    const root = document.documentElement;
    root.dataset.season = look.season;
    root.dataset.motif = look.motif;
    root.style.setProperty('--season-light', look.light);
    root.style.setProperty('--season-glint', look.glint);
    return () => {
      delete root.dataset.season;
      delete root.dataset.motif;
      root.style.removeProperty('--season-light');
      root.style.removeProperty('--season-glint');
    };
  });
</script>
