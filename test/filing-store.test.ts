import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useFilingStore } from '../app/stores/filing'
import { useMailStore } from '../app/stores/mail'
import { useReaderStore } from '../app/stores/reader'

const backend = vi.hoisted(() => ({
  moves: [] as [number[], string][],
  restored: [] as number[][],
  blocked: [] as string[],
  failure: null as string | null,
}))

vi.mock('~/bindings', () => ({
  commands: {
    moveMessages: async (messages: number[], to: string) => {
      if (backend.failure) throw backend.failure
      backend.moves.push([messages, to])
      return null
    },
    restoreFromTrash: async (messages: number[]) => {
      backend.restored.push(messages)
      return null
    },
    blockSender: async (address: string) => {
      backend.blocked = [...backend.blocked, address.toLowerCase()].sort()
      return null
    },
    unblockSender: async (address: string) => {
      backend.blocked = backend.blocked.filter(a => a !== address)
      return null
    },
    blockedSenders: async () => backend.blocked,
    openThread: async (id: number) => ({ id, accountId: 1, subject: 'Fil', archived: false, messages: [{ id: 10 }, { id: 11 }] }),
    markThreadRead: async () => null,
    listRows: async () => [],
    unreadCount: async () => 0,
    unreadByAccount: async () => ({}),
  },
  events: {},
}))

const thread = { id: 5, accountId: 1, subject: 'Fil', archived: false, messages: [{ id: 10 }, { id: 11 }] } as never

describe('useFilingStore', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    backend.moves = []
    backend.restored = []
    backend.blocked = []
    backend.failure = null
    useMailStore().accounts = [{ id: 1, kind: 'imap', email: 'moi@exemple.fr', label: 'Travail', viewMode: 'clean' }] as never
  })

  it('archiver le fil ouvert range tous ses messages et ferme la lecture', async () => {
    const reader = useReaderStore()
    await reader.open(5)
    expect(reader.thread?.id).toBe(5)
    await useFilingStore().fileThread(thread, 'archive')
    expect(backend.moves).toEqual([[[10, 11], 'archive']])
    expect(reader.thread).toBeNull()
  })

  it('supprimer le fil ouvert envoie ses messages à la corbeille et ferme la lecture ; un message supprimé se remet', async () => {
    const reader = useReaderStore()
    await reader.open(5)
    const filing = useFilingStore()
    await filing.fileThread(thread, 'trash')
    expect(backend.moves).toEqual([[[10, 11], 'trash']])
    expect(reader.thread).toBeNull()
    await filing.restoreFromTrash({ id: 10 } as never)
    expect(backend.restored).toEqual([[10]])
  })

  it('remettre un fil dans la boîte de réception le laisse ouvert', async () => {
    const reader = useReaderStore()
    await reader.open(5)
    await useFilingStore().fileThread(thread, 'inbox')
    expect(backend.moves).toEqual([[[10, 11], 'inbox']])
    expect(reader.thread?.id).toBe(5)
  })

  it('un rangement refusé laisse le fil ouvert et remonte l’erreur', async () => {
    const reader = useReaderStore()
    await reader.open(5)
    backend.failure = 'Rangement impossible : hors ligne'
    await expect(useFilingStore().fileThread(thread, 'junk')).rejects.toBe(backend.failure)
    expect(reader.thread?.id).toBe(5)
  })

  it('un message seul est rangé sans fermer le fil', async () => {
    const reader = useReaderStore()
    await reader.open(5)
    await useFilingStore().fileMessage({ id: 11 } as never, 'junk')
    expect(backend.moves).toEqual([[[11], 'junk']])
    expect(reader.thread?.id).toBe(5)
  })

  it('la liste des expéditeurs bloqués suit les blocages', async () => {
    const filing = useFilingStore()
    await filing.block('Promo@Pub.example')
    expect(filing.blocked).toEqual(['promo@pub.example'])
    await filing.unblock('promo@pub.example')
    expect(filing.blocked).toEqual([])
  })
})
