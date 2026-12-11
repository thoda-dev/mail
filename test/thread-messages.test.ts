import { beforeEach, describe, expect, it, vi } from 'vitest'
import { effectScope, nextTick, reactive } from 'vue'
import { useThreadMessages } from '../app/composables/useThreadMessages'

const backend = vi.hoisted(() => ({
  messages: [] as { id: number, snippet?: string }[],
  listeners: new Set<(event: { payload: { accountId: number, threadIds: number[] } }) => void>(),
}))

vi.mock('~/bindings', () => ({
  commands: {
    openThread: async (id: number) => ({ id, messages: structuredClone(backend.messages) }),
  },
  events: {
    mailChanged: {
      listen: async (cb: (event: { payload: { accountId: number, threadIds: number[] } }) => void) => {
        backend.listeners.add(cb)
        return () => backend.listeners.delete(cb)
      },
    },
  },
}))

const changed = (threadIds: number[]) => backend.listeners.forEach(cb => cb({ payload: { accountId: 1, threadIds } }))

const flush = () => new Promise(resolve => setTimeout(resolve, 0))

describe('useThreadMessages', () => {
  beforeEach(() => {
    backend.messages = [{ id: 1 }, { id: 2 }]
    backend.listeners.clear()
  })

  it('actualise l’aperçu d’un message dont le corps vient d’être téléchargé', async () => {
    const state = reactive({ row: { threadId: 7, date: 100, messageCount: 2 }, expanded: true })
    const scope = effectScope()
    const messages = scope.run(() => useThreadMessages(() => state.row, () => state.expanded))!
    await flush()

    // Corps téléchargé à l'ouverture : ni la date ni le nombre de messages du fil ne changent.
    backend.messages[0]!.snippet = 'Chiffres clés'
    changed([8])
    await flush()
    expect(messages.value[0]?.snippet).toBeUndefined()
    changed([7])
    await flush()
    expect(messages.value[0]?.snippet).toBe('Chiffres clés')

    scope.stop()
    expect(backend.listeners.size).toBe(0)
  })

  it('charge les messages au dépliage seulement', async () => {
    const state = reactive({ row: { threadId: 7, date: 100, messageCount: 2 }, expanded: false })
    const messages = effectScope().run(() => useThreadMessages(() => state.row, () => state.expanded))!
    await flush()
    expect(messages.value).toEqual([])
    state.expanded = true
    await flush()
    expect(messages.value.map(m => m.id)).toEqual([1, 2])
  })

  it('ajoute un message plus ancien arrivé dans le fil déplié', async () => {
    const state = reactive({ row: { threadId: 7, date: 100, messageCount: 2 }, expanded: true })
    const messages = effectScope().run(() => useThreadMessages(() => state.row, () => state.expanded))!
    await flush()

    // La synchro de l'historique ajoute un message ancien : la date du fil, celle du plus récent, ne bouge pas.
    backend.messages.unshift({ id: 0 })
    state.row = { ...state.row, messageCount: 3 }
    await nextTick()
    await flush()
    expect(messages.value.map(m => m.id)).toEqual([0, 1, 2])
  })

  it('ne recharge pas un fil inchangé quand la liste se rafraîchit', async () => {
    const state = reactive({ row: { threadId: 7, date: 100, messageCount: 2 }, expanded: true })
    const messages = effectScope().run(() => useThreadMessages(() => state.row, () => state.expanded))!
    await flush()
    backend.messages.push({ id: 3 })
    state.row = { ...state.row }
    await nextTick()
    await flush()
    expect(messages.value.map(m => m.id)).toEqual([1, 2])
  })
})
