<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";

  let {
    title,
    onclose,
    width = 700,
    backdropCloses = true,
    children,
    footer,
  }: {
    title: string;
    onclose: () => void;
    width?: number;
    /// Off for anything a stray click should not throw away.
    backdropCloses?: boolean;
    children: Snippet;
    footer?: Snippet;
  } = $props();

  function key(e: KeyboardEvent) {
    if (e.key === "Escape") onclose();
  }
</script>

<svelte:window onkeydown={key} />

<div class="backdrop" role="presentation" onmousedown={(e) => backdropCloses && e.target === e.currentTarget && onclose()}>
  <div class="modal" style:width="{width}px" role="dialog" aria-label={title}>
    <header>
      <h2>{title}</h2>
      <button class="ghost icon" onclick={onclose} title="Close"><Icon name="x" /></button>
    </header>
    <div class="body scroll">{@render children()}</div>
    {#if footer}<footer>{@render footer()}</footer>{/if}
  </div>
</div>

<style>
  .backdrop {
    position: fixed; inset: 0; z-index: 50;
    background: rgba(5, 6, 8, 0.6);
    display: grid; place-items: center;
    animation: fade 0.12s ease-out;
  }
  .modal {
    max-width: calc(100vw - 60px);
    max-height: calc(100vh - 80px);
    display: flex; flex-direction: column;
    background: var(--panel);
    border: 1px solid var(--line-strong);
    border-radius: 15px;
    box-shadow: 0 30px 80px rgba(0, 0, 0, 0.5);
  }
  header { display: flex; align-items: center; justify-content: space-between; padding: 18px 20px 12px 25px; }
  .body { padding: 5px 25px 20px; display: flex; flex-direction: column; gap: 18px; }
  footer {
    display: flex; justify-content: flex-end; gap: 10px;
    padding: 15px 20px; border-top: 1px solid var(--line);
  }
  @keyframes fade { from { opacity: 0; } }
</style>
