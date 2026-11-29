<script lang="ts">
  import { ui } from "./state.svelte";
  import Icon from "./Icon.svelte";

  let { onclose }: { onclose?: () => void } = $props();
  let box: HTMLDivElement | undefined = $state();

  $effect(() => {
    ui.log.length;
    if (box) box.scrollTop = box.scrollHeight;
  });

  function copy() {
    navigator.clipboard.writeText(ui.log.map((l) => l.text).join("\n"));
  }
  const time = (t: number) => new Date(t).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
</script>

<div class="log">
  <div class="bar">
    <span class="caps">Activity</span>
    <span class="grow"></span>
    <button class="ghost small" onclick={copy} disabled={!ui.log.length}>Copy</button>
    <button class="ghost small" onclick={() => (ui.log = [])} disabled={!ui.log.length}>Clear</button>
    {#if onclose}<button class="ghost small icon" onclick={onclose}><Icon name="x" size={18} /></button>{/if}
  </div>
  <div class="lines scroll" bind:this={box}>
    {#each ui.log as line}
      <div class="line {line.level}"><span class="t">{time(line.at)}</span>{line.text}</div>
    {:else}
      <div class="faint">Nothing yet.</div>
    {/each}
  </div>
</div>

<style>
  .log { height: 100%; display: flex; flex-direction: column; }
  .bar { display: flex; align-items: center; gap: 5px; padding: 8px 10px 8px 18px; border-bottom: 1px solid var(--line); }
  .lines { flex: 1; padding: 10px 18px; font-family: var(--mono); font-size: 15px; user-select: text; }
  .line { white-space: pre-wrap; word-break: break-word; padding: 1px 0; }
  .t { color: var(--faint); margin-right: 12px; }
  .good { color: var(--good); }
  .warn { color: var(--warn); }
  .error { color: var(--bad); }
</style>
