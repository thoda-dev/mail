import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { nextTick, ref } from 'vue'
import type { Ref } from 'vue'
import { useMailStore } from '../app/stores/mail'
import { currentLang, setLang } from '../app/i18n'

// Faux backend : un cache en mémoire et des écouteurs d'événements déclenchables à la main.
const backend = vi.hoisted(() => ({
  rows: [] as { threadId: number, unread?: boolean }[],
  /** Ordre et fil gardé des relectures de la liste, dans l'ordre. */
  listedOrders: [] as { unreadFirst?: boolean, keepThread?: number | null }[],
  accounts: [] as { id: number }[],
  listeners: new Map<string, (event: { payload: unknown }) => void>(),
  /** Appelé pendant la lecture initiale de la liste, après la prise de l'instantané. */
  duringFirstRead: null as null | (() => void),
  /** Erreurs de synchro déjà connues du backend au lancement. */
  syncStates: {} as Record<number, { syncing: boolean, error: string | null, lastSynced: number | null }>,
  /** Appelé juste avant que le backend réponde à `syncStates()`. */
  beforeSyncStates: null as null | (() => void),
  /** Filtre de comptes des relectures de la liste, dans l'ordre. */
  listedAccounts: [] as (number[] | null)[],
  /** Filtre des relectures de la liste, dans l'ordre. */
  listedFilters: [] as string[],
  prefsAccounts: null as number[] | null,
  /** Retient le retrait d'un compte (SQLite, trousseau) jusqu'à sa résolution. */
  removalGate: null as Promise<void> | null,
  /** Retient la lecture des préférences jusqu'à sa résolution. */
  prefsGate: null as Promise<void> | null,
  /** Appelé à chaque lecture des préférences. */
  onGetPrefs: null as null | (() => void),
  /** Sauvegardes des préférences en cours : chacune attend qu'on la termine. */
  saves: [] as { prefs: { filter: string, mode: string }, done: () => void }[],
  /** Retient la réponse sur la langue du système jusqu'à sa résolution. */
  systemLanguageGate: null as Promise<void> | null,
  /** Début de la période des relectures de la liste, dans l'ordre. */
  listedSince: [] as (number | null | undefined)[],
}))

// Horloge du jour, propre à chaque test : un store d'un test précédent ne la suit pas.
const clock = vi.hoisted(() => ({ now: null as unknown as Ref<Date> }))
vi.mock('~/composables/useNow', () => ({ useNow: () => clock.now }))

vi.mock('~/bindings', () => {
  const event = (name: string) => ({
    listen: async (cb: (event: { payload: unknown }) => void) => {
      backend.listeners.set(name, cb)
      return () => backend.listeners.delete(name)
    },
  })
  return {
    commands: {
      getPrefs: async () => (await backend.prefsGate, backend.onGetPrefs?.(), { accounts: backend.prefsAccounts, filter: 'all', mode: 'threads', drawerWidth: 560, drawerPinned: false, updateChannel: 'stable' }),
      setPrefs: (prefs: { filter: string, mode: string, accounts: number[] | null }) =>
        new Promise<null>(resolve => backend.saves.push({
          prefs: { ...prefs },
          done: () => {
            backend.prefsAccounts = prefs.accounts
            resolve(null)
          },
        })),
      systemLanguage: async () => (await backend.systemLanguageGate, 'fr'),
      listAccounts: async () => [...backend.accounts],
      listGroups: async () => [],
      listAccountAddresses: async () => [],
      unreadByAccount: async () => ({}),
      unreadCount: async () => 0,
      countRows: async () => backend.rows.length,
      monthCounts: async () => [],
      syncStates: async () => {
        backend.beforeSyncStates?.()
        return { ...backend.syncStates }
      },
      clearDemo: async () => null,
      removeAccount: async (id: number) => {
        await backend.removalGate
        // Le backend retire le compte de la sélection, et revient à « tous » s'il était le seul coché.
        const selection = backend.prefsAccounts
        const kept = selection?.filter(a => a !== id) ?? null
        backend.prefsAccounts = kept && kept.length === 0 && selection!.length > 0 ? null : kept
        return null
      },
      listRows: async (query: { accounts: number[] | null, filter: string }) => {
        backend.listedAccounts.push(query.accounts)
        backend.listedFilters.push(query.filter)
        backend.listedSince.push((query as { since?: number | null }).since)
        backend.listedOrders.push({ unreadFirst: (query as { unreadFirst?: boolean }).unreadFirst, keepThread: (query as { keepThread?: number | null }).keepThread })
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
      mailboxReplaced: event('mailboxReplaced'),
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
    backend.syncStates = {}
    backend.beforeSyncStates = null
    backend.listedAccounts = []
    backend.listedFilters = []
    backend.listedOrders = []
    backend.listedSince = []
    clock.now = ref(new Date())
    backend.prefsAccounts = null
    backend.removalGate = null
    backend.prefsGate = null
    backend.onGetPrefs = null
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

  it('relit les 30 derniers jours au changement de jour, pas une autre période', async () => {
    const mail = useMailStore()
    await mail.init()
    const reads = backend.listedSince.length
    clock.now.value = new Date(Date.now() + 24 * 3600 * 1000)
    await vi.waitFor(() => expect(backend.listedSince).toHaveLength(reads + 1), { timeout: 500 })

    await mail.setPeriod({ kind: 'month', year: 2026, month: 1 })
    const afterMonth = backend.listedSince.length
    clock.now.value = new Date(Date.now() + 48 * 3600 * 1000)
    await nextTick()
    await Promise.resolve()
    expect(backend.listedSince).toHaveLength(afterMonth)
  })

  it('relit la liste quand la synchro change le cache après le lancement', async () => {
    const mail = useMailStore()
    await mail.init()
    syncWrites('mailChanged')
    await vi.waitFor(() => expect(mail.rows).toHaveLength(1), { timeout: 500 })
  })

  it('compte les remplacements de boîte de chaque compte, et l’identité de sa boîte change avec eux', async () => {
    const store = useMailStore()
    await store.init()
    const account = { id: 1, kind: 'imap', email: 'moi@exemple.fr' } as never
    const before = store.mailboxKey(account)
    backend.listeners.get('mailboxReplaced')!({ payload: { accountId: 1 } })
    backend.listeners.get('mailboxReplaced')!({ payload: { accountId: 1 } })
    expect(store.replacedMailboxes).toEqual({ 1: 2 })
    expect(store.mailboxKey(account)).not.toBe(before)
  })

  it('enregistre les préférences dans l’ordre des modifications', async () => {
    const mail = useMailStore()
    await mail.init()

    // Deux contrôles modifiés coup sur coup.
    const first = mail.setFilter('sent')
    const second = mail.setMode('lines')
    await vi.waitFor(() => expect(backend.saves).toHaveLength(1))
    await new Promise(resolve => setTimeout(resolve, 20))
    expect(backend.saves, 'la seconde sauvegarde attend la première').toHaveLength(1)

    backend.saves[0]!.done()
    await vi.waitFor(() => expect(backend.saves).toHaveLength(2))
    expect(backend.saves[1]!.prefs).toEqual(expect.objectContaining({ filter: 'sent', mode: 'lines' }))
    backend.saves[1]!.done()
    await Promise.all([first, second])
  })

  it('relit la liste avec le nouveau filtre sans attendre l’enregistrement de la préférence', async () => {
    const mail = useMailStore()
    await mail.init()
    // L'enregistrement attend son tour derrière un lot de synchro.
    const changing = mail.setFilter('unread')
    await new Promise(resolve => setTimeout(resolve, 0))
    expect(backend.listedFilters.at(-1)).toBe('unread')
    backend.saves[0]!.done()
    await changing
  })

  it('« non lus d’abord » demande la liste triée et la coupe en deux sections, sauf avec le filtre Non lus', async () => {
    backend.rows = [{ threadId: 1, unread: true }, { threadId: 2, unread: false }]
    const mail = useMailStore()
    await mail.init()
    expect(mail.sections).toBeNull()

    const changing = mail.setUnreadFirst(true)
    await new Promise(resolve => setTimeout(resolve, 0))
    expect(backend.listedOrders.at(-1)?.unreadFirst).toBe(true)
    expect(mail.sections?.map(s => [s.label, s.rows.map(r => r.threadId)])).toEqual([['Non lus', [1]], ['Lus', [2]]])
    backend.saves[0]!.done()
    await changing

    const filtering = mail.setFilter('unread')
    await new Promise(resolve => setTimeout(resolve, 0))
    expect(backend.listedOrders.at(-1)?.unreadFirst).toBe(false)
    expect(mail.sections).toBeNull()
    backend.saves[1]!.done()
    await filtering
  })

  it('un fil non lu ouvert reste dans les non lus une fois lu ; un fil déjà lu ouvert ne remonte pas', async () => {
    backend.rows = [{ threadId: 1, unread: true }, { threadId: 2, unread: false }]
    const mail = useMailStore()
    await mail.init()
    const changing = mail.setUnreadFirst(true)
    await new Promise(resolve => setTimeout(resolve, 0))
    backend.saves[0]!.done()
    await changing

    mail.keepThread = 1
    backend.rows = [{ threadId: 1, unread: false }, { threadId: 2, unread: false }]
    await mail.refresh()
    expect(backend.listedOrders.at(-1)?.keepThread).toBe(1)
    expect(mail.sections?.map(s => [s.label, s.rows.map(r => r.threadId)])).toEqual([['Non lus', [1]], ['Lus', [2]]])

    // Un fil déjà lu ouvert sans fermer le premier : la liste se relit d'elle-même, et ses sections suivent l'ordre des lignes en attendant.
    const reads = backend.listedOrders.length
    mail.keepThread = 2
    expect(mail.sections?.map(s => [s.label, s.rows.map(r => r.threadId)])).toEqual([['Non lus', [1]], ['Lus', [2]]])
    backend.rows = [{ threadId: 2, unread: false }, { threadId: 1, unread: false }]
    await vi.waitFor(() => expect(backend.listedOrders.length).toBeGreaterThan(reads))
    expect(backend.listedOrders.at(-1)?.keepThread).toBeNull()
    await vi.waitFor(() => expect(mail.sections?.map(s => [s.label, s.rows.map(r => r.threadId)])).toEqual([['Lus', [2, 1]]]))
  })

  it('garde l’erreur de synchro d’un compte jusqu’à la prochaine passe réussie', async () => {
    const mail = useMailStore()
    await mail.init()
    const status = (payload: { accountId: number, syncing: boolean, error: string | null }) =>
      backend.listeners.get('syncStatus')?.({ payload })

    status({ accountId: 1, syncing: true, error: null })
    status({ accountId: 1, syncing: false, error: 'mot de passe refusé' })
    expect(mail.syncErrors).toEqual({ 1: 'mot de passe refusé' })

    // Pendant la passe suivante, l'erreur reste affichée ; elle part si la passe réussit.
    status({ accountId: 1, syncing: true, error: null })
    expect(mail.syncErrors).toEqual({ 1: 'mot de passe refusé' })
    status({ accountId: 1, syncing: false, error: null })
    expect(mail.syncErrors).toEqual({})
  })

  it('retient l’heure de la dernière passe réussie de chaque compte', async () => {
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date('2026-12-10T18:00:00Z'))
    const mail = useMailStore()
    await mail.init()
    const status = (payload: { accountId: number, syncing: boolean, error: string | null }) =>
      backend.listeners.get('syncStatus')?.({ payload })

    status({ accountId: 1, syncing: true, error: null })
    expect(mail.lastSynced[1]).toBeUndefined()
    status({ accountId: 1, syncing: false, error: null })
    expect(mail.lastSynced[1]).toBe(Date.parse('2026-12-10T18:00:00Z'))

    // Une passe en échec ne change pas l'heure de la dernière réussie.
    vi.setSystemTime(new Date('2026-12-10T18:15:00Z'))
    status({ accountId: 1, syncing: false, error: 'hors ligne' })
    expect(mail.lastSynced[1]).toBe(Date.parse('2026-12-10T18:00:00Z'))
    vi.useRealTimers()
  })

  it('affiche les erreurs de synchro survenues avant son lancement', async () => {
    backend.syncStates = { 3: { syncing: false, error: 'mot de passe absent du trousseau', lastSynced: null } }
    const mail = useMailStore()
    await mail.init()
    expect(mail.syncErrors).toEqual({ 3: 'mot de passe absent du trousseau' })
  })

  it('reprend les synchros lancées et terminées avant son lancement', async () => {
    backend.syncStates = {
      1: { syncing: true, error: null, lastSynced: null },
      2: { syncing: false, error: null, lastSynced: 1765389600000 },
    }
    const mail = useMailStore()
    await mail.init()
    expect([...mail.syncing]).toEqual([1])
    expect(mail.lastSynced).toEqual({ 2: 1765389600000 })
  })

  it('garde l’état relu quand une nouvelle passe démarre pendant le lancement', async () => {
    backend.syncStates = { 3: { syncing: false, error: 'mot de passe absent du trousseau', lastSynced: 1765389600000 } }
    backend.beforeSyncStates = () =>
      backend.listeners.get('syncStatus')?.({ payload: { accountId: 3, syncing: true, error: null } })
    const mail = useMailStore()
    await mail.init()
    expect(mail.syncErrors).toEqual({ 3: 'mot de passe absent du trousseau' })
    expect(mail.lastSynced).toEqual({ 3: 1765389600000 })
    expect([...mail.syncing]).toEqual([3], 'l’événement plus récent l’emporte')
  })

  it('ne restaure pas un état relu qu’une passe terminée pendant le lancement a remplacé', async () => {
    backend.syncStates = { 3: { syncing: true, error: 'mot de passe absent du trousseau', lastSynced: null } }
    backend.beforeSyncStates = () =>
      backend.listeners.get('syncStatus')?.({ payload: { accountId: 3, syncing: false, error: null } })
    const mail = useMailStore()
    await mail.init()
    expect(mail.syncErrors).toEqual({})
    expect([...mail.syncing]).toEqual([])
  })

  it('relit la liste avec le filtre remis à « tous » après le retrait du seul compte coché', async () => {
    backend.prefsAccounts = [2]
    const mail = useMailStore()
    await mail.init()
    await mail.removeAccount(2)
    expect(backend.listedAccounts.at(-1)).toBeNull()
  })

  it('n’écrase pas le nettoyage du retrait par une sauvegarde encore en cours', async () => {
    backend.accounts = [{ id: 1 }, { id: 2 }]
    const mail = useMailStore()
    await mail.init()
    const choosing = mail.setAccounts([2])
    const removing = mail.removeAccount(2)
    await new Promise(resolve => setTimeout(resolve, 0))
    backend.saves[0]!.done()
    await Promise.all([choosing, removing])

    expect(backend.prefsAccounts).toBeNull()
    expect(mail.prefs.accounts).toBeNull()
    expect(backend.listedAccounts.at(-1)).toBeNull()
  })

  it('garde la sélection choisie pendant un retrait, sans le compte retiré', async () => {
    backend.accounts = [{ id: 1 }, { id: 2 }, { id: 3 }]
    const mail = useMailStore()
    await mail.init()
    let release!: () => void
    backend.removalGate = new Promise(resolve => (release = resolve))
    const removing = mail.removeAccount(2)
    await new Promise(resolve => setTimeout(resolve, 0))

    // Pendant que le retrait attend le trousseau, l'utilisateur coche 1 et 2.
    const choosing = mail.setAccounts([1, 2])
    release()
    await removing
    await new Promise(resolve => setTimeout(resolve, 0))
    backend.saves[0]!.done()
    await choosing

    expect(mail.prefs.accounts).toEqual([1])
    expect(backend.prefsAccounts).toEqual([1])
  })

  it('garde les choix faits pendant la relecture des préférences qui suit un retrait', async () => {
    backend.accounts = [{ id: 1 }, { id: 2 }, { id: 3 }]
    const mail = useMailStore()
    await mail.init()
    let release!: () => void
    backend.prefsGate = new Promise(resolve => (release = resolve))
    const removing = mail.removeAccount(2)
    await new Promise(resolve => setTimeout(resolve, 0))

    // Le retrait est fait, la relecture des préférences attend : l'utilisateur change sa sélection et son filtre.
    const choosing = mail.setAccounts([1, 3])
    const filtering = mail.setFilter('unread')
    release()
    await removing
    for (let i = 0; i < 2; i++) {
      await new Promise(resolve => setTimeout(resolve, 0))
      backend.saves[i]?.done()
    }
    await Promise.all([choosing, filtering])

    expect(mail.prefs.accounts).toEqual([1, 3])
    expect(mail.prefs.filter).toBe('unread')
    expect(backend.saves.at(-1)?.prefs).toEqual(expect.objectContaining({ accounts: [1, 3], filter: 'unread' }))
  })

  it('oublie l’état de synchro des comptes retirés', async () => {
    backend.accounts = [{ id: 1, kind: 'demo' }, { id: 2, kind: 'imap' }] as { id: number }[]
    const mail = useMailStore()
    await mail.init()
    const status = (payload: { accountId: number, syncing: boolean, error: string | null }) =>
      backend.listeners.get('syncStatus')?.({ payload })
    status({ accountId: 1, syncing: false, error: 'hors ligne' })
    status({ accountId: 1, syncing: true, error: null })
    status({ accountId: 2, syncing: false, error: null })
    status({ accountId: 2, syncing: true, error: null })

    // Un identifiant libéré peut être réattribué à un prochain compte : rien ne doit lui rester.
    await mail.clearDemo()
    expect(mail.syncing.has(1)).toBe(false)
    expect(mail.syncErrors[1]).toBeUndefined()
    expect(mail.lastSynced[1]).toBeUndefined()

    await mail.removeAccount(2)
    expect(mail.syncing.has(2)).toBe(false)
    expect(mail.lastSynced[2]).toBeUndefined()
  })

  it('garde l’état d’un nouveau compte qui reprend l’identifiant d’un compte retiré', async () => {
    backend.accounts = [{ id: 2 }]
    const mail = useMailStore()
    await mail.init()
    const status = (payload: { accountId: number, syncing: boolean, error: string | null }) =>
      backend.listeners.get('syncStatus')?.({ payload })
    status({ accountId: 2, syncing: false, error: 'hors ligne' })

    // Retrait terminé côté backend ; pendant la relecture qui suit, un nouveau compte n° 2 termine sa première passe.
    backend.onGetPrefs = () => status({ accountId: 2, syncing: false, error: null })
    await mail.removeAccount(2)
    expect(mail.lastSynced[2]).toBeDefined()
    expect(mail.syncErrors[2]).toBeUndefined()
  })
  it('une langue imposée pendant que celle du système se lit n’est pas écrasée par sa réponse', async () => {
    setLang('fr')
    let release!: () => void
    backend.systemLanguageGate = new Promise(resolve => (release = resolve))
    const mail = useMailStore()
    void mail.savePrefs({ language: 'system' })
    void mail.savePrefs({ language: 'en' })
    release()
    await new Promise(resolve => setTimeout(resolve, 0))
    expect(currentLang()).toBe('en')
    backend.systemLanguageGate = null
    setLang('fr')
  })
})
