import { ref } from 'vue'
import { createSharedComposable, tryOnScopeDispose, useEventListener } from '@vueuse/core'

function msUntilNextDay(now: Date): number {
  const next = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1)
  return next.getTime() - now.getTime() + 1000
}

/**
 * Heure courante réactive, actualisée au changement de jour : les dates relatives
 * de la liste (« 09:14 », « Hier », « Lun. ») restent justes si l'appli reste ouverte.
 * Une minuterie peut prendre du retard pendant une mise en veille : on vérifie aussi
 * au retour au premier plan.
 */
export const useNow = createSharedComposable(() => {
  const now = ref(new Date())
  let timer: ReturnType<typeof setTimeout> | undefined

  function tick() {
    now.value = new Date()
    clearTimeout(timer)
    timer = setTimeout(tick, msUntilNextDay(now.value))
  }

  function checkDay() {
    const current = new Date()
    if (current.toDateString() !== now.value.toDateString()) tick()
  }

  tick()
  // Plus aucune ligne affichée (filtre sans résultat…) : la minuterie s'arrête.
  // createSharedComposable recrée une instance quand les lignes reviennent.
  tryOnScopeDispose(() => clearTimeout(timer))
  if (typeof document !== 'undefined') {
    useEventListener(document, 'visibilitychange', checkDay)
    useEventListener(window, 'focus', checkDay)
  }

  return now
})
