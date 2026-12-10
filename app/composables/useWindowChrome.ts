import { getCurrentWindow } from '@tauri-apps/api/window'

/**
 * Sur macOS, la barre de titre native est masquée (titleBarStyle « Overlay ») :
 * les boutons de fenêtre se superposent à l'en-tête, qui leur réserve de la place.
 * En plein écran, macOS les cache : la place réservée disparaît aussi.
 */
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
