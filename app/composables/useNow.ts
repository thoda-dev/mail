import { ref } from 'vue'
import { createSharedComposable, tryOnScopeDispose, useEventListener } from '@vueuse/core'

function msUntilNextDay(now: Date): number {
  const next = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1)
  return next.getTime() - now.getTime() + 1000
}

/** Heure courante, actualisée au changement de jour (et au retour de veille) pour que les dates relatives de la liste restent justes. */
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
  // Plus aucune ligne affichée : la minuterie s'arrête, createSharedComposable en recrée une au besoin.
  tryOnScopeDispose(() => clearTimeout(timer))
  if (typeof document !== 'undefined') {
    useEventListener(document, 'visibilitychange', checkDay)
    useEventListener(window, 'focus', checkDay)
  }

  return now
})
