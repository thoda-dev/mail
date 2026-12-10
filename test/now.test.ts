import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { effectScope } from 'vue'
import { useNow } from '../app/composables/useNow'
import { formatListDate } from '../app/utils/date'

describe('useNow', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    vi.setSystemTime(new Date(2026, 11, 10, 23, 59, 0))
  })
  afterEach(() => vi.useRealTimers())

  it('fait passer « 09:14 » à « Hier » après minuit', () => {
    const scope = effectScope()
    const now = scope.run(() => useNow())!
    const morning = new Date(2026, 11, 10, 9, 14).getTime() / 1000

    expect(formatListDate(morning, now.value)).toBe('09:14')
    vi.advanceTimersByTime(2 * 60 * 1000)
    expect(formatListDate(morning, now.value)).toBe('Hier')

    // Et le lendemain encore, sans aucune autre activité.
    vi.advanceTimersByTime(24 * 3600 * 1000)
    expect(formatListDate(morning, now.value)).not.toBe('Hier')
    scope.stop()
  })

  it('libère sa minuterie quand plus aucune ligne ne l’utilise', () => {
    const first = effectScope()
    first.run(() => useNow())
    expect(vi.getTimerCount()).toBe(1)
    first.stop()
    expect(vi.getTimerCount()).toBe(0)

    // Les lignes réapparaissent : une seule minuterie, pas deux.
    const second = effectScope()
    second.run(() => useNow())
    expect(vi.getTimerCount()).toBe(1)
    second.stop()
  })
})
