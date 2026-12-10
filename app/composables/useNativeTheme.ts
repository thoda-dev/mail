import { getCurrentWindow } from '@tauri-apps/api/window'

/** Aligne la barre de titre native sur le thème choisi (en mode « système », Tauri suit l'OS lui-même). */
export function useNativeTheme() {
  const colorMode = useColorMode()

  watch(
    () => colorMode.preference,
    (preference) => {
      if (!inTauri) return
      const theme = preference === 'light' || preference === 'dark' ? preference : null
      getCurrentWindow().setTheme(theme).catch(() => {})
    },
    { immediate: true },
  )
}
