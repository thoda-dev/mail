import { getCurrentWindow } from '@tauri-apps/api/window'

/** Sur macOS, les boutons de fenêtre se superposent à l'en-tête (barre de titre « Overlay ») ; il leur réserve de la place, sauf en plein écran. */
export const useWindowChrome = createSharedComposable(() => {
  const isMac = inTauri && navigator.userAgent.includes('Mac')
  const fullscreen = ref(false)
  const reserveTrafficLights = computed(() => isMac && !fullscreen.value)

  if (isMac) {
    const win = getCurrentWindow()
    const update = async () => {
      fullscreen.value = await win.isFullscreen()
    }
    update()
    win.onResized(update)
  }

  return { isMac, reserveTrafficLights }
})
