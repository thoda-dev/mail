import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useMailStore } from '../app/stores/mail'

// Faux backend : un cache en mémoire et des écouteurs d'événements déclenchables à la main.
const backend = vi.hoisted(() => ({
  rows: [] as { threadId: number }[],
  accounts: [] as { id: number }[],
  listeners: new Map<string, (event: { payload: unknown }) => void>(),
  /** Appelé pendant la lecture initiale de la liste, après la prise de l'instantané. */
  duringFirstRead: null as null | (() => void),
  /** Sauvegardes des préférences en cours : chacune attend qu'on la termine. */
  saves: [] as { prefs: { unreadOnly: boolean, mode: string }, done: () => void }[],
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
      getPrefs: async () => ({ accounts: null, unreadOnly: false, mode: 'threads', drawerWidth: 560, drawerPinned: false, updateChannel: 'stable' }),
      setPrefs: (prefs: { unreadOnly: boolean, mode: string }) =>
        new Promise<null>(resolve => backend.saves.push({ prefs: { ...prefs }, done: () => resolve(null) })),
      listAccounts: async () => [...backend.accounts],
      unreadCount: async () => 0,
      listRows: async () => {
        const snapshot = [...backend.rows]
        const hook = backend.duringFirstRead
        backend.duringFirstRead = null
        hook?.()
        return snapshot
      },
    },
    events: {
      mailChanged: event('mailChanged'),
      accountsChanged: event('accountsChanged'),
      syncStatus: event('syncStatus'),
    },
  }
})

/** La synchro écrit dans le cache et prévient le front, comme le fait Rust. */
function syncWrites(kind: 'mailChanged' | 'accountsChanged') {
  if (kind === 'mailChanged') backend.rows.push({ threadId: backend.rows.length + 1 })
  else backend.accounts.push({ id: backend.accounts.length + 1 })
  backend.listeners.get(kind)?.({ payload: kind === 'mailChanged' ? { accountId: 1, threadIds: [1] } : null })
}

describe('useMailStore.init', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    backend.rows = []
    backend.accounts = []
    backend.listeners.clear()
    backend.duringFirstRead = null
    backend.saves = []
  })

  it('ne perd pas les messages synchronisés pendant la lecture initiale', async () => {
    backend.duringFirstRead = () => syncWrites('mailChanged')
    const mail = useMailStore()
    await mail.init()
    await vi.waitFor(() => expect(mail.rows).toHaveLength(1), { timeout: 500 })
  })

  it('ne perd pas les comptes ajoutés pendant la lecture initiale', async () => {
    backend.duringFirstRead = () => syncWrites('accountsChanged')
    const mail = useMailStore()
    await mail.init()
    await vi.waitFor(() => expect(mail.accounts).toHaveLength(1), { timeout: 500 })
  })

  it('relit la liste quand la synchro change le cache après le lancement', async () => {
    const mail = useMailStore()
    await mail.init()
    syncWrites('mailChanged')
    await vi.waitFor(() => expect(mail.rows).toHaveLength(1), { timeout: 500 })
  })

  it('enregistre les préférences dans l’ordre des modifications', async () => {
    const mail = useMailStore()
    await mail.init()

    // Deux contrôles modifiés coup sur coup.
    const first = mail.setUnreadOnly(true)
    const second = mail.setMode('lines')
    await vi.waitFor(() => expect(backend.saves).toHaveLength(1))
    await new Promise(resolve => setTimeout(resolve, 20))
    expect(backend.saves, 'la seconde sauvegarde attend la première').toHaveLength(1)

    backend.saves[0]!.done()
    await vi.waitFor(() => expect(backend.saves).toHaveLength(2))
    expect(backend.saves[1]!.prefs).toEqual(expect.objectContaining({ unreadOnly: true, mode: 'lines' }))
    backend.saves[1]!.done()
    await Promise.all([first, second])
  })
})
