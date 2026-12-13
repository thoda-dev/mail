import { watch } from 'vue'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { inTauri } from '~/utils/backend'

/** Pastille de l'icône : les fils non lus de tous les comptes, quel que soit le filtre affiché. Rien sans non lu. */
export function dockBadge(perAccount: Record<number, number>): number | undefined {
  const total = Object.values(perAccount).reduce((sum, n) => sum + n, 0)
  return total > 0 ? total : undefined
}

export function useDockBadge(perAccount: () => Record<number, number>) {
  watch(() => dockBadge(perAccount()), (count) => {
    if (inTauri) getCurrentWindow().setBadgeCount(count).catch(() => {})
  }, { immediate: true })
}
