<script lang="ts">
  // A determinate bar with a count and what is happening right now. Before
  // the first count arrives it shows an indeterminate sweep, so it never looks
  // frozen at zero.
  import type { Progress } from "./state.svelte";

  let { progress, compact = false }: { progress: Progress | undefined; compact?: boolean } = $props();
  const pct = $derived(progress && progress.total > 0 ? Math.round((progress.done / progress.total) * 100) : 0);
  const indeterminate = $derived(!progress || progress.total === 0 || progress.done === 0);
</script>

<div class="wrap" class:compact>
  {#if !compact}
    <div class="row text">
      <span class="ellipsis grow">{progress?.label || "Working…"}</span>
      {#if progress && progress.total > 0}<b>{progress.done} / {progress.total}</b>{/if}
    </div>
  {/if}
  <div class="track" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow={pct}>
    <div class="fill" class:indeterminate style:width={indeterminate ? "30%" : `${pct}%`}></div>
  </div>
</div>

<style>
  .wrap { display: flex; flex-direction: column; gap: 6px; min-width: 0; flex: 1; }
  .text { font-size: 15px; }
  .track { height: 8px; border-radius: 4px; background: var(--line-strong); overflow: hidden; }
  .compact .track { height: 6px; }
  .fill { height: 100%; border-radius: 4px; background: var(--accent); transition: width 0.25s ease-out; }
  .fill.indeterminate { animation: sweep 1.2s ease-in-out infinite; }
  @keyframes sweep {
    from { transform: translateX(-100%); }
    to { transform: translateX(340%); }
  }
</style>
