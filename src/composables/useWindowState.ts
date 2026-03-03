import { onMounted, onUnmounted } from 'vue';

let saveTimer: ReturnType<typeof setTimeout> | null = null;

function isTauri(): boolean {
  return !!(window as any).__TAURI_INTERNALS__;
}

export function useWindowState() {
  if (!isTauri()) return;

  let appWindow: any = null;
  let LogicalSize: any = null;
  let LogicalPosition: any = null;

  async function ensureImports() {
    if (!appWindow) {
      const mod = await import('@tauri-apps/api/window');
      appWindow = mod.getCurrentWindow();
      LogicalSize = mod.LogicalSize;
      LogicalPosition = mod.LogicalPosition;
    }
  }

  async function saveWindowState() {
    try {
      await ensureImports();
      if (!appWindow) return;
      const factor = await appWindow.scaleFactor();
      const position = await appWindow.outerPosition();
      const size = await appWindow.outerSize();
      const state = {
        x: position.x / factor,
        y: position.y / factor,
        width: size.width / factor,
        height: size.height / factor,
      };
      localStorage.setItem('pholix-window-state', JSON.stringify(state));
    } catch {
      // ignore errors during save
    }
  }

  async function restoreWindowState() {
    try {
      await ensureImports();
      if (!appWindow) return;
      const saved = localStorage.getItem('pholix-window-state');
      if (!saved) return;
      const state = JSON.parse(saved);
      if (state.width && state.height) {
        await appWindow.setSize(new LogicalSize(state.width, state.height));
      }
      if (state.x !== undefined && state.y !== undefined) {
        await appWindow.setPosition(new LogicalPosition(state.x, state.y));
      }
    } catch {
      // ignore errors during restore
    }
  }

  function debouncedSave() {
    if (saveTimer) clearTimeout(saveTimer);
    saveTimer = setTimeout(saveWindowState, 500);
  }

  onMounted(async () => {
    await restoreWindowState();
    window.addEventListener('resize', debouncedSave);
  });

  onUnmounted(() => {
    window.removeEventListener('resize', debouncedSave);
    if (saveTimer) clearTimeout(saveTimer);
  });
}
