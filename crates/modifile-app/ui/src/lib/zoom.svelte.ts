// Page zoom: Ctrl + / Ctrl - / Ctrl 0 and Ctrl + wheel, remembered between
// runs. The webview's own zoom, so the whole layout scales the way a browser
// zoom does, rather than CSS scaling that would break full-height layouts.
import { getCurrentWebview } from "@tauri-apps/api/webview";

/// 100% is the app at its own sizes, which are already set large in the
/// stylesheet (16px text). Zoom is only ever the user's own adjustment.
export const DEFAULT_ZOOM = 1;
const MIN = 0.6;
const MAX = 2.0;
const STEP = 0.1;
// Not "modifile.zoom": the first build stored 1.25 there, meaning the old
// smaller sizes enlarged — which these sizes now are at 1.
const KEY = "modifile.zoom.level";

/// The level the user sees: 1 is 100%.
export const zoom = $state({ level: DEFAULT_ZOOM });

function load(): number {
  try {
    const raw = localStorage.getItem(KEY);
    const saved = raw === null ? NaN : Number(raw);
    if (Number.isFinite(saved) && saved >= MIN && saved <= MAX) return saved;
  } catch {
    /* storage unavailable: use the default */
  }
  return DEFAULT_ZOOM;
}

export async function setZoom(level: number) {
  const next = Math.round(Math.min(MAX, Math.max(MIN, level)) * 100) / 100;
  zoom.level = next;
  try {
    localStorage.setItem(KEY, String(next));
  } catch {
    /* not remembered, still applied */
  }
  try {
    await getCurrentWebview().setZoom(next);
  } catch {
    /* outside Tauri (a plain browser): nothing to zoom */
  }
}

/// Apply the saved zoom and listen for the shortcuts. Returns a cleanup.
export function installZoom(): () => void {
  setZoom(load());

  const onKey = (e: KeyboardEvent) => {
    if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
    if (e.key === "=" || e.key === "+" || e.code === "NumpadAdd") {
      e.preventDefault();
      setZoom(zoom.level + STEP);
    } else if (e.key === "-" || e.key === "_" || e.code === "NumpadSubtract") {
      e.preventDefault();
      setZoom(zoom.level - STEP);
    } else if (e.key === "0" || e.code === "Numpad0") {
      e.preventDefault();
      setZoom(DEFAULT_ZOOM);
    }
  };
  const onWheel = (e: WheelEvent) => {
    if (!e.ctrlKey) return;
    e.preventDefault();
    setZoom(zoom.level + (e.deltaY < 0 ? STEP : -STEP));
  };
  window.addEventListener("keydown", onKey);
  window.addEventListener("wheel", onWheel, { passive: false });
  return () => {
    window.removeEventListener("keydown", onKey);
    window.removeEventListener("wheel", onWheel);
  };
}
