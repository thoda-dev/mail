import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useMailStore } from '../app/stores/mail'
import { useReaderStore } from '../app/stores/reader'
import { useComposerStore } from '../app/stores/composer'
import { useShown } from '../app/composables/useShown'

type Thread = { id: number, accountId: number, subject: string, messages: { id: number, messageId: string, unread: boolean }[] }

const backend = vi.hoisted(() => ({
  threads: new Map<number, Thread>(),
  /** Retient l'ouverture d'un fil jusqu'à sa résolution. */
  gates: new Map<number, Promise<void>>(),
  marked: [] as number[],
  keptThreads: [] as (number | null)[],
  viewModes: [] as [number, string][],
  reveals: [] as [number, number | null][],
  revealedMarks: [] as (number | null)[],
  listeners: new Map<string, (event: { payload: unknown }) => void>(),
}))

vi.mock('~/bindings', () => {
  const event = (name: string) => ({
    listen: async (cb: (event: { payload: unknown }) => void) => {
      backend.listeners.set(name, cb)
      return () => backend.listeners.delete(name)
    },
  })
  return {
    commands: {
      getPrefs: async () => ({ accounts: null, filter: 'unread', mode: 'threads', drawerWidth: 560, drawerPinned: false, updateChannel: 'stable' }),
      setPrefs: async () => null,
      listAccounts: async () => [{ id: 1, viewMode: 'clean' }],
      listGroups: async () => [],
      listAccountAddresses: async () => [],
      unreadByAccount: async () => ({}),
      unreadCount: async () => 0,
      syncStates: async () => ({}),
      listRows: async (query: { keepThread: number | null }) => {
        backend.keptThreads.push(query.keepThread)
        return []
      },
      openThread: async (id: number, reveal: number | null) => {
        backend.reveals.push([id, reveal])
        // Le fil est lu à l'appel : une réponse retenue renvoie son état d'alors.
        const thread = backend.threads.get(id)
        const snapshot = thread && structuredClone(thread)
        await backend.gates.get(id)
        if (!snapshot) throw new Error('introuvable : fil')
        return snapshot
      },
      messageThread: async (id: number) =>
        [...backend.threads.values()].find(t => t.messages.some(m => m.id === id))?.id ?? null,
      markThreadRead: async (id: number) => {
        backend.marked.push(id)
        backend.threads.get(id)!.messages.forEach(m => (m.unread = false))
        return null
      },
      setUnread: async (id: number, message: number | null, unread: boolean, revealed: number | null) => {
        backend.revealedMarks.push(revealed)
        const messages = backend.threads.get(id)!.messages
        const target = message === null ? (unread ? messages.slice(-1) : messages) : messages.filter(m => m.id === message)
        target.forEach(m => (m.unread = unread))
        backend.listeners.get('mailChanged')?.({ payload: { accountId: 1, threadIds: [id] } })
        return null
      },
      setViewMode: async (account: number, mode: string) => {
        backend.viewModes.push([account, mode])
        return null
      },
    },
    events: {
      mailChanged: event('mailChanged'),
      accountsChanged: event('accountsChanged'),
      mailboxReplaced: event('mailboxReplaced'),
      syncStatus: event('syncStatus'),
    },
  }
})

const tick = () => new Promise(resolve => setTimeout(resolve, 0))

function thread(id: number, unread: boolean[]): Thread {
  return { id, accountId: 1, subject: `Fil ${id}`, messages: unread.map((u, i) => ({ id: id * 10 + i, messageId: `m${id * 10 + i}@exemple.fr`, unread: u })) }
}

describe('useReaderStore', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    backend.threads = new Map([[1, thread(1, [false, true])], [2, thread(2, [false])]])
    backend.gates = new Map()
    backend.marked = []
    backend.keptThreads = []
    backend.viewModes = []
    backend.reveals = []
    backend.revealedMarks = []
    backend.listeners.clear()
    // Comptes déjà chargés, comme dans l'appli au moment d'ouvrir un fil.
    useMailStore().accounts = [{ id: 1, viewMode: 'clean' }] as never
  })

  it('ouvre un fil sur son dernier message, le marque lu et le garde dans la liste', async () => {
    const mail = useMailStore()
    await mail.init()
    const reader = useReaderStore()
    await reader.init()

    await reader.open(1)
    expect(reader.thread?.id).toBe(1)
    expect(reader.focusId).toBe(11)
    expect(backend.marked).toEqual([1])
    await mail.refresh()
    expect(backend.keptThreads.at(-1)).toBe(1)
  })

  it('demande le message ciblé même s\'il est masqué (spam, corbeille), y compris aux relectures du fil', async () => {
    const reader = useReaderStore()
    await reader.init()
    await reader.open(1, 99)
    backend.listeners.get('mailChanged')!({ payload: { accountId: 1, threadIds: [1] } })
    await tick()
    await reader.open(2)
    expect(backend.reveals).toEqual([[1, 99], [1, 99], [2, null]])
  })

  it('compte chaque demande de mise en avant, même du message déjà ciblé', async () => {
    const reader = useReaderStore()
    await reader.open(1, 10)
    const first = reader.focusRequests
    await reader.open(1, 10)
    expect(reader.focusId).toBe(10)
    expect(reader.focusRequests).toBe(first + 1)
  })

  it('ferme le fil d’un compte dont la boîte est remplacée, pas celui d’un autre compte', async () => {
    const reader = useReaderStore()
    await reader.init()
    await reader.open(1)

    backend.listeners.get('mailboxReplaced')!({ payload: { accountId: 2 } })
    await tick()
    expect(reader.thread?.id).toBe(1)

    backend.listeners.get('mailboxReplaced')!({ payload: { accountId: 1 } })
    await tick()
    expect(reader.thread).toBeNull()
  })

  it('n’affiche pas un fil encore en chargement quand une boîte est remplacée', async () => {
    const reader = useReaderStore()
    await reader.init()
    let release!: () => void
    backend.gates.set(2, new Promise<void>(resolve => (release = resolve)))
    const opening = reader.open(2)
    await tick()

    backend.listeners.get('mailboxReplaced')!({ payload: { accountId: 1 } })
    release()
    await opening
    expect(reader.thread).toBeNull()
  })

  it('cible le message demandé', async () => {
    const reader = useReaderStore()
    await reader.open(1, 10)
    expect(reader.focusId).toBe(10)
  })

  it('ne marque rien quand tout est déjà lu', async () => {
    const reader = useReaderStore()
    await reader.open(2)
    expect(backend.marked).toEqual([])
  })

  it('à la fermeture, relit la liste sans garder le fil', async () => {
    const mail = useMailStore()
    await mail.init()
    const reader = useReaderStore()
    await reader.open(1)
    await reader.close()
    expect(reader.thread).toBeNull()
    expect(backend.keptThreads.at(-1)).toBeNull()
  })

  it('ignore l’ouverture d’un fil remplacé entre-temps', async () => {
    const reader = useReaderStore()
    let release!: () => void
    backend.gates.set(1, new Promise(resolve => (release = resolve)))
    const first = reader.open(1)
    await reader.open(2)
    release()
    await first
    expect(reader.thread?.id).toBe(2)
    expect(backend.marked).toEqual([])
  })

  it('recharge le fil ouvert quand il change, et marque lu ce qui arrive', async () => {
    const reader = useReaderStore()
    await reader.init()
    await reader.open(2)
    backend.threads.get(2)!.messages.push({ id: 29, unread: true })
    backend.listeners.get('mailChanged')?.({ payload: { accountId: 1, threadIds: [2] } })
    await tick()
    await tick()
    expect(reader.thread?.messages.map(m => m.id)).toEqual([20, 29])
    expect(backend.marked).toEqual([2])
  })

  it('n’écrase pas un rechargement récent par un plus ancien', async () => {
    const reader = useReaderStore()
    await reader.init()
    await reader.open(2)
    const changed = () => backend.listeners.get('mailChanged')?.({ payload: { accountId: 1, threadIds: [2] } })

    // Le premier rechargement lit le fil avant l'arrivée d'un message, et répond après le second.
    backend.gates.set(2, new Promise(resolve => setTimeout(resolve, 10)))
    changed()
    backend.gates.delete(2)
    backend.threads.get(2)!.messages.push({ id: 29, unread: false })
    changed()
    await new Promise(resolve => setTimeout(resolve, 20))
    expect(reader.thread?.messages.map(m => m.id)).toEqual([20, 29])
  })

  it('suit le fil ouvert quand la synchro le réunit à un autre', async () => {
    const mail = useMailStore()
    const reader = useReaderStore()
    await reader.init()
    await reader.open(2)

    // Le fil 2 rejoint le fil 1 et disparaît : seul le fil conservé est signalé.
    backend.threads.get(1)!.messages.push(...backend.threads.get(2)!.messages)
    backend.threads.delete(2)
    backend.listeners.get('mailChanged')?.({ payload: { accountId: 1, threadIds: [1] } })
    await tick()
    await tick()
    await tick()
    expect(reader.thread?.id).toBe(1)
    expect(reader.thread?.messages.map(m => m.id)).toEqual([10, 11, 20])
    expect(reader.focusId).toBe(20)
    expect(mail.keepThread).toBe(1)
    expect(backend.marked).toEqual([1])
  })

  it('la réponse en cours suit le fil réuni à un autre', async () => {
    useMailStore().accounts = [{ id: 1, kind: 'imap', email: 'moi@exemple.fr', viewMode: 'clean' }] as never
    const reader = useReaderStore()
    const composer = useComposerStore()
    await reader.init()
    await reader.open(2)
    composer.replies[composer.reply(reader.thread!)!]!.body = 'Ma réponse en cours'

    backend.threads.get(1)!.messages.push(...backend.threads.get(2)!.messages)
    backend.threads.delete(2)
    backend.listeners.get('mailChanged')?.({ payload: { accountId: 1, threadIds: [1] } })
    await tick()
    await tick()
    await tick()
    expect(reader.thread?.id).toBe(1)
    expect(composer.replies[composer.reply(reader.thread!)!]?.body).toBe('Ma réponse en cours')
  })

  it('suit le fil fusionné même quand l’événement cite aussi le fil disparu', async () => {
    const reader = useReaderStore()
    await reader.init()
    await reader.open(2)

    // Le même lot touche le fil 2 puis le réunit au fil 1 : l'événement cite les deux.
    backend.threads.get(1)!.messages.push(...backend.threads.get(2)!.messages)
    backend.threads.delete(2)
    backend.listeners.get('mailChanged')?.({ payload: { accountId: 1, threadIds: [1, 2] } })
    await tick()
    await tick()
    await tick()
    expect(reader.thread?.id).toBe(1)
    expect(reader.thread?.messages.map(m => m.id)).toEqual([10, 11, 20])
  })

  it('change le mode d’affichage du compte du fil', async () => {
    const mail = useMailStore()
    await mail.init()
    const reader = useReaderStore()
    await reader.open(2)
    expect(reader.viewMode).toBe('clean')
    await reader.setViewMode('text')
    expect(backend.viewModes).toEqual([[1, 'text']])
    expect(reader.viewMode).toBe('text')
  })

  it('se ferme quand le compte du fil disparaît', async () => {
    const mail = useMailStore()
    await mail.init()
    const reader = useReaderStore()
    let release!: () => void
    backend.gates.set(1, new Promise(resolve => (release = resolve)))
    await reader.open(2)
    const loading = reader.open(1)

    // Le compte est retiré pendant le chargement d'un fil.
    mail.accounts = []
    await tick()
    release()
    await loading
    expect(reader.thread).toBeNull()
    expect(mail.keepThread).toBeNull()
  })

  it('n’affiche pas un fil dont le compte est retiré pendant sa première ouverture', async () => {
    const mail = useMailStore()
    await mail.init()
    const reader = useReaderStore()
    let release!: () => void
    backend.gates.set(1, new Promise(resolve => (release = resolve)))
    const loading = reader.open(1)

    mail.accounts = []
    await tick()
    release()
    await loading
    expect(reader.thread).toBeNull()
    expect(reader.error).toBeNull()
    expect(mail.keepThread).toBeNull()
    expect(backend.marked).toEqual([])
  })

  it('n’affiche pas le rechargement d’un fil quitté pendant l’ouverture d’un autre', async () => {
    const reader = useReaderStore()
    await reader.init()
    await reader.open(2)
    let release!: () => void
    backend.gates.set(1, new Promise(resolve => (release = resolve)))
    const opening = reader.open(1)

    // Le fil 2, encore affiché, change pendant que le fil 1 s'ouvre : son rechargement répond après.
    backend.gates.set(2, new Promise(resolve => setTimeout(resolve, 5)))
    backend.listeners.get('mailChanged')?.({ payload: { accountId: 1, threadIds: [2] } })
    release()
    await opening
    await new Promise(resolve => setTimeout(resolve, 10))
    expect(reader.thread?.id).toBe(1)
  })

  it('signale un fil disparu, sans rien laisser derrière', async () => {
    const mail = useMailStore()
    await mail.init()
    const reader = useReaderStore()
    await reader.open(99)
    expect(reader.thread).toBeNull()
    expect(reader.error).toContain('introuvable')
    expect(mail.keepThread).toBeNull()
  })

  it('garde le fil affiché quand l’ouverture d’un autre échoue', async () => {
    const mail = useMailStore()
    await mail.init()
    const reader = useReaderStore()
    await reader.open(2)
    await reader.open(99)
    expect(reader.thread?.id).toBe(2)
    expect(reader.error).toContain('introuvable')
    expect(mail.keepThread).toBe(2)

    // Le fil affiché se recharge encore normalement.
    await reader.init()
    backend.threads.get(2)!.messages.push({ id: 29, unread: false })
    backend.listeners.get('mailChanged')?.({ payload: { accountId: 1, threadIds: [2] } })
    await tick()
    await tick()
    expect(reader.thread?.messages.map(m => m.id)).toEqual([20, 29])
  })
  it('un fil ou un message remis en non lu le reste, même relu par la synchro, jusqu’à la prochaine ouverture', async () => {
    const mail = useMailStore()
    await mail.init()
    const reader = useReaderStore()
    await reader.init()
    await reader.open(1)
    expect(backend.marked).toEqual([1])

    await reader.setUnread(null, true)
    await tick()
    expect(reader.thread?.messages.map(m => m.unread)).toEqual([false, true])
    expect(backend.marked).toEqual([1])

    await reader.setUnread(10, true)
    await tick()
    expect(reader.thread?.messages.map(m => m.unread)).toEqual([true, true])
    expect(backend.marked).toEqual([1])

    await reader.open(1)
    expect(backend.marked).toEqual([1, 1])
  })

  it('pendant la rédaction d’un nouveau message, le fil resté ouvert derrière n’est plus visible', async () => {
    const mail = useMailStore()
    await mail.init()
    const reader = useReaderStore()
    await reader.init()
    await reader.open(1)
    expect(reader.shownThread?.id).toBe(1)
    const composer = useComposerStore()
    composer.openNew()
    expect(reader.thread?.id).toBe(1)
    expect(reader.shownThread).toBeNull()
    composer.closeNew()
    expect(reader.shownThread?.id).toBe(1)
  })

  it('pendant la rédaction d’un nouveau message, la liste ne situe plus le fil masqué (j / k partent du début)', async () => {
    const mail = useMailStore()
    await mail.init()
    const reader = useReaderStore()
    await reader.init()
    await reader.open(1)
    const shown = useShown()
    expect(shown.value.thread?.threadId).toBe(1)
    useComposerStore().openNew()
    expect(shown.value.thread).toBeNull()
  })

  it('une ouverture qui échoue laisse au fil affiché son non-lu et son message révélé', async () => {
    const mail = useMailStore()
    await mail.init()
    const reader = useReaderStore()
    await reader.init()
    await reader.open(1, 11)
    await reader.setUnread(null, true)
    await tick()

    await reader.open(99)
    expect(reader.error).not.toBeNull()
    expect(reader.thread?.id).toBe(1)
    backend.reveals = []
    backend.listeners.get('mailChanged')?.({ payload: { accountId: 1, threadIds: [1] } })
    await tick()
    expect(backend.marked).toEqual([1])
    expect(backend.reveals).toEqual([[1, 11]])
  })

  it('relire un seul message laisse non lus les autres messages remis en non lu', async () => {
    const mail = useMailStore()
    await mail.init()
    const reader = useReaderStore()
    await reader.init()
    await reader.open(1)
    await reader.setUnread(10, true)
    await reader.setUnread(11, true)
    await tick()
    expect(reader.thread?.messages.map(m => m.unread)).toEqual([true, true])

    await reader.setUnread(10, false)
    await tick()
    expect(reader.thread?.messages.map(m => m.unread)).toEqual([false, true])
    expect(backend.marked).toEqual([1])
  })

  it('le marquage du fil compte le message révélé par la recherche', async () => {
    const mail = useMailStore()
    await mail.init()
    const reader = useReaderStore()
    await reader.init()
    await reader.open(1, 11)
    await reader.setUnread(null, false)
    await reader.setUnread(null, true)
    expect(backend.revealedMarks).toEqual([11, 11])

    await reader.open(2)
    await reader.setUnread(null, true)
    expect(backend.revealedMarks).toEqual([11, 11, null])
  })

  it('depuis la liste, un fil fermé se marque sans s’ouvrir, et le fil ouvert passe par la lecture', async () => {
    const mail = useMailStore()
    await mail.init()
    const reader = useReaderStore()
    await reader.init()
    await reader.markThread(2, null, true)
    expect(backend.threads.get(2)!.messages.map(m => m.unread)).toEqual([true])
    expect(reader.thread).toBeNull()
    expect(backend.reveals).toEqual([])

    await reader.open(1, 11)
    await reader.markThread(1, null, true)
    await tick()
    expect(backend.revealedMarks).toEqual([null, 11])
    expect(backend.marked).toEqual([1])
  })
})
