<script lang="ts">
  // A small fixed set of line icons, drawn inline so nothing is fetched.
  let { name, size = 20 }: { name: string; size?: number } = $props();

  const paths: Record<string, string> = {
    home: "M3 10.5 12 3l9 7.5M5 9v11h5v-6h4v6h5V9",
    settings:
      "M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6Zm7.4-3a7.4 7.4 0 0 0-.1-1.3l2-1.6-2-3.4-2.4 1a7.6 7.6 0 0 0-2.2-1.3L14.3 3h-4l-.4 2.4a7.6 7.6 0 0 0-2.2 1.3l-2.4-1-2 3.4 2 1.6a7.4 7.4 0 0 0 0 2.6l-2 1.6 2 3.4 2.4-1a7.6 7.6 0 0 0 2.2 1.3l.4 2.4h4l.4-2.4a7.6 7.6 0 0 0 2.2-1.3l2.4 1 2-3.4-2-1.6c.1-.4.1-.9.1-1.3Z",
    play: "M7 4v16l13-8Z",
    plus: "M12 5v14M5 12h14",
    search: "M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14Zm9 3-4.3-4.3",
    download: "M12 4v11m0 0-4-4m4 4 4-4M5 20h14",
    refresh: "M20 11a8 8 0 0 0-14.6-4.5M4 4v4h4M4 13a8 8 0 0 0 14.6 4.5M20 20v-4h-4",
    server: "M4 5h16v6H4zM4 13h16v6H4zM8 8h.01M8 16h.01",
    folder: "M3 6.5A1.5 1.5 0 0 1 4.5 5H9l2 2h8.5A1.5 1.5 0 0 1 21 8.5v9a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 17.5Z",
    box: "M21 8 12 3 3 8v8l9 5 9-5ZM3 8l9 5 9-5M12 13v8",
    layers: "m12 3 9 5-9 5-9-5Zm-9 9 9 5 9-5M3 16l9 5 9-5",
    trash: "M4 7h16M9 7V4h6v3m-8 0 1 13h8l1-13",
    x: "M6 6l12 12M18 6 6 18",
    check: "m5 12 5 5 9-10",
    alert: "M12 8v5m0 3h.01M10.3 3.9 2.6 17.5A2 2 0 0 0 4.3 20.5h15.4a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0Z",
    link: "M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1",
    file: "M14 3H6v18h12V7Zm0 0v4h4",
    edit: "M4 20h4L19 9l-4-4L4 16Zm9-13 4 4",
    pin: "M9 4h6l-1 6 4 3H6l4-3Zm3 9v8",
    terminal: "M4 5h16v14H4zM7 10l3 2-3 2m5 0h5",
    chevron: "m9 6 6 6-6 6",
    back: "m15 6-6 6 6 6",
    external: "M14 4h6v6m0-6-9 9M18 14v6H4V6h6",
    list: "M8 6h13M8 12h13M8 18h13M3.5 6h.01M3.5 12h.01M3.5 18h.01",
    sliders: "M4 6h10m4 0h2M4 12h4m4 0h8M4 18h12m4 0h0M16 4v4M10 10v4M18 16v4",
    package: "M16.5 9.4 7.5 4.2M21 16V8l-9-5-9 5v8l9 5Zm-18-8 9 5 9-5M12 13v8",
    upload: "M12 20V9m0 0-4 4m4-4 4 4M5 4h14",
    cpu: "M7 7h10v10H7zM9 2v3m6-3v3M9 19v3m6-3v3M2 9h3m-3 6h3m14-6h3m-3 6h3",
    activity: "M3 12h4l3-8 4 16 3-8h4",
  };
</script>

<svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor"
  stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
  <path d={paths[name] ?? ""} />
</svg>
