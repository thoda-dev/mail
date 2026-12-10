import { beforeEach, describe, expect, it, vi } from 'vitest'
import { effectScope, nextTick, reactive, ref } from 'vue'
import { useMessageContent } from '../app/composables/useMessageContent'

const backend = vi.hoisted(() => ({ calls: [] as [number, string, boolean][], offline: false, cached: false }))

vi.mock('~/bindings', () => ({
  commands: {
    messageContent: async (id: number, mode: string, remote: boolean) => {
      backend.calls.push([id, mode, remote])
      if (backend.offline && backend.cached) return { text: 'Ancien corps', html: null, blockedImages: 0, incomplete: 'hors ligne' }
      if (backend.offline) throw new Error('Téléchargement du message impossible')
      return { text: `Corps ${id}`, html: null, blockedImages: 0, incomplete: null }
    },
  },
}))

const flush = () => new Promise(resolve => setTimeout(resolve, 0))

describe('useMessageContent', () => {
  beforeEach(() => {
    backend.calls = []
    backend.offline = false
    backend.cached = false
  })

  it('ne redemande pas le corps quand le fil rechargé remplace le message par un identique', async () => {
    const props = reactive({ message: { id: 5 }, mode: 'clean' as const })
    const remote = ref(false)
    const { content } = effectScope().run(() => useMessageContent(() => props.message, () => props.mode, remote))!
    await flush()
    expect(content.value?.text).toBe('Corps 5')

    // Un corps téléchargé ailleurs dans le fil recharge tout le fil : nouveaux objets, mêmes messages.
    props.message = { id: 5 }
    await nextTick()
    await flush()
    expect(backend.calls).toEqual([[5, 'clean', false]])

    remote.value = true
    await flush()
    props.message = { id: 6 }
    await flush()
    expect(backend.calls).toEqual([[5, 'clean', false], [5, 'clean', true], [6, 'clean', true]])
  })

  it('retente un téléchargement échoué au rechargement du fil, ou à la demande', async () => {
    backend.offline = true
    const props = reactive({ message: { id: 5 }, mode: 'clean' as const })
    const { content, error, retry } = effectScope().run(() => useMessageContent(() => props.message, () => props.mode, ref(false)))!
    await flush()
    expect(error.value).toContain('impossible')

    // Toujours hors ligne : le rechargement retente, l'erreur reste.
    props.message = { id: 5 }
    await flush()
    expect(backend.calls).toHaveLength(2)
    expect(error.value).toContain('impossible')

    backend.offline = false
    await retry()
    expect(error.value).toBeNull()
    expect(content.value?.text).toBe('Corps 5')

    // Chargé : un nouveau rechargement ne redemande rien.
    props.message = { id: 5 }
    await flush()
    expect(backend.calls).toHaveLength(3)
  })

  it('retente aussi un corps affiché depuis un cache incomplet', async () => {
    backend.offline = true
    backend.cached = true
    const props = reactive({ message: { id: 5 }, mode: 'clean' as const })
    const { content } = effectScope().run(() => useMessageContent(() => props.message, () => props.mode, ref(false)))!
    await flush()
    expect(content.value?.incomplete).toBe('hors ligne')

    backend.offline = false
    props.message = { id: 5 }
    await flush()
    expect(content.value?.text).toBe('Corps 5')
    expect(content.value?.incomplete).toBeNull()
  })

  it('recharge un message dont la synchro vient de découvrir la citation', async () => {
    const props = reactive({ message: { id: 5, quoteInThread: null as number | null }, mode: 'clean' as const })
    effectScope().run(() => useMessageContent(() => props.message, () => props.mode, ref(false)))
    await flush()

    // L'original arrive : la réponse est redécoupée, son résumé porte désormais une citation.
    props.message = { id: 5, quoteInThread: 1 }
    await flush()
    expect(backend.calls).toHaveLength(2)

    // Le compte change encore, le découpage non : rien à recharger.
    props.message = { id: 5, quoteInThread: 0 }
    await flush()
    props.message = { id: 6, quoteInThread: null }
    await flush()
    expect(backend.calls).toEqual([[5, 'clean', false], [5, 'clean', false], [6, 'clean', false]])
  })
})
