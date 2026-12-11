import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useSearchStore } from '../app/stores/search'

const backend = vi.hoisted(() => ({
  queries: [] as string[],
  /** Réponses en attente, résolues à la main pour ordonner les retours. */
  pending: [] as { query: string, resolve: (hits: unknown[]) => void }[],
}))

vi.mock('~/bindings', () => ({
  commands: {
    searchMessages: (query: string) => {
      backend.queries.push(query)
      return new Promise((resolve) => {
        backend.pending.push({ query, resolve })
      })
    },
  },
  events: {},
}))

const hit = (subject: string) => ({ threadId: 1, messageId: 1, subject }) as never

describe('useSearchStore', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    backend.queries = []
    backend.pending = []
    vi.useFakeTimers()
  })

  it('attend la fin de la frappe avant de chercher', async () => {
    const search = useSearchStore()
    search.setTerm('fa')
    search.setTerm('fac')
    search.setTerm('facture')
    expect(search.loading).toBe(true)
    await vi.advanceTimersByTimeAsync(200)
    expect(backend.queries).toEqual(['facture'])
    backend.pending[0]!.resolve([hit('Facture')])
    await vi.runAllTimersAsync()
    expect(search.hits.map(h => h.subject)).toEqual(['Facture'])
    expect(search.loading).toBe(false)
  })

  it('une réponse en retard ne remplace pas une plus récente', async () => {
    const search = useSearchStore()
    search.setTerm('facture')
    await vi.advanceTimersByTimeAsync(200)
    search.setTerm('de:claire')
    await vi.advanceTimersByTimeAsync(200)
    backend.pending[1]!.resolve([hit('Mise en prod')])
    await vi.runAllTimersAsync()
    backend.pending[0]!.resolve([hit('Facture')])
    await vi.runAllTimersAsync()
    expect(search.hits.map(h => h.subject)).toEqual(['Mise en prod'])
  })

  it('une saisie trop courte ou vidée ne cherche rien et efface les résultats', async () => {
    const search = useSearchStore()
    search.setTerm('facture')
    await vi.advanceTimersByTimeAsync(200)
    backend.pending[0]!.resolve([hit('Facture')])
    await vi.runAllTimersAsync()
    search.setTerm(' f ')
    await vi.advanceTimersByTimeAsync(200)
    expect(backend.queries).toEqual(['facture'])
    expect(search.hits).toEqual([])
    expect(search.loading).toBe(false)
  })
})
