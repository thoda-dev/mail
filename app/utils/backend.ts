import { isTauri } from '@tauri-apps/api/core'
import { openUrl } from '@tauri-apps/plugin-opener'

/** Vrai dans l'appli Tauri, faux dans un simple navigateur (`pnpm dev` seul). */
export const inTauri = isTauri()

/**
 * Ouvre un lien dans le navigateur système. Dans Tauri, un lien `target="_blank"`
 * ne fait rien : les nouvelles fenêtres sont refusées par défaut.
 */
export async function openExternal(url: string) {
  if (inTauri) await openUrl(url)
  else window.open(url, '_blank', 'noopener')
}
