import { computed, ref, watch } from 'vue'
import { defineStore } from 'pinia'
import { useDebounceFn } from '@vueuse/core'
import type { UnlistenFn } from '@tauri-apps/api/event'
import { commands, events } from '~/bindings'
import type { AccountAddress_Serialize, AccountGroup_Serialize, Account_Serialize, LanguagePref, ListFilter, ListMode, ListQuery_Deserialize, ListRow_Serialize, MonthCount, Prefs_Serialize } from '~/bindings'
import { setLang, t } from '~/i18n'
import { useNow } from '~/composables/useNow'
import { periodBounds } from '~/utils/period'
import type { Period } from '~/utils/period'

/** Lignes lues au plus pour une période : au-delà, la liste invite à en choisir une plus courte. */
export const LIST_LIMIT = 500

/** État de l'écran principal. Le cache SQLite côté Rust fait foi : la liste est relue à chaque `mailChanged`, jamais par polling. */
export const useMailStore = defineStore('mail', () => {
  const ready = ref(false)
  const error = ref<string | null>(null)
  const prefs = ref<Prefs_Serialize>({
    accounts: null,
    filter: 'all',
    mode: 'threads',
    unreadFirst: false,
    drawerWidth: 560,
    drawerPinned: false,
    updateChannel: 'stable',
    language: 'system',
    notifications: true,
    composerMode: 'visual',
  })
  const accounts = ref<Account_Serialize[]>([])
  const groups = ref<AccountGroup_Serialize[]>([])
  /** Adresses d'envoi des comptes, en plus de leur principale. */
  const addresses = ref<AccountAddress_Serialize[]>([])
  const unreadByAccount = ref<Record<number, number>>({})
  /** Remplacements de boîte de chaque compte depuis le lancement (autre serveur ou identifiant, copie locale effacée). */
  const replacedMailboxes = ref<Record<number, number>>({})
  const rows = ref<ListRow_Serialize[]>([])
  /** Période affichée, les 30 derniers jours à chaque lancement. */
  const period = ref<Period>({ kind: 'recent' })
  /** Lignes de la période, au-delà de la limite comprises. */
  const total = ref(0)
  /** Lignes de chaque mois, toutes périodes confondues, du plus récent au plus ancien. */
  const months = ref<MonthCount[]>([])
  const unreadCount = ref(0)
  const syncing = ref(new Set<number>())
  /** Fil ouvert dans le drawer : il reste dans la liste « Non lus » jusqu'à sa fermeture. */
  const keepThread = ref<number | null>(null)
  /** Fil ouvert alors qu'il était non lu : avec « non lus d'abord », il garde sa place parmi les non lus jusqu'à sa fermeture. Un fil déjà lu qu'on ouvre ne remonte pas. */
  const keptUnread = ref<number | null>(null)
  watch(keepThread, (id) => {
    keptUnread.value = id !== null && rows.value.some(r => r.threadId === id && r.unread) ? id : null
  }, { flush: 'sync' })
  /** Fil maintenu de la dernière relecture : les sections suivent l'ordre des lignes reçues, pas un fil maintenu que la liste ne reflète pas encore. */
  const rowsKept = ref<number | null>(null)
  /** Dernière erreur de synchro par compte : affichée jusqu'à la prochaine passe réussie. */
  const syncErrors = ref<Record<number, string>>({})
  /** Fin de la dernière passe réussie de chaque compte (ms), depuis le lancement. */
  const lastSynced = ref<Record<number, number>>({})

  const hasAccounts = computed(() => accounts.value.length > 0)
  /** Les brouillons sont tous montrés, quelle que soit leur date. */
  const periodApplies = computed(() => prefs.value.filter !== 'drafts')
  /** Toutes mes adresses, principales et d'envoi, en minuscules. */
  const myEmails = computed(() => new Set([...accounts.value.map(a => a.email), ...addresses.value.map(a => a.email)].map(e => e.toLowerCase())))
  const hasDemo = computed(() => accounts.value.some(a => a.kind === 'demo'))
  /** « Non lus d'abord » s'applique : le filtre Non lus n'a que des non lus, et les brouillons sont tous lus. */
  const unreadFirst = computed(() => prefs.value.unreadFirst && prefs.value.filter !== 'unread' && prefs.value.filter !== 'drafts')
  /** Sections « Non lus » puis « Lus », dans l'ordre de la liste (trié par Rust) ; null sans « non lus d'abord ». */
  const sections = computed(() => {
    if (!unreadFirst.value) return null
    const unread = rows.value.filter(r => r.unread || r.threadId === rowsKept.value)
    const read = rows.value.filter(r => !(r.unread || r.threadId === rowsKept.value))
    return [{ key: 'unread', label: t('list.sections.unread'), rows: unread }, { key: 'read', label: t('list.sections.read'), rows: read }].filter(s => s.rows.length > 0)
  })
  const selectedAccounts = computed(() => {
    const ids = prefs.value.accounts
    return ids ? accounts.value.filter(a => ids.includes(a.id)) : accounts.value
  })

  // Une relecture plus ancienne qui répond en retard ne doit pas écraser un résultat plus récent.
  let lastRefresh = 0

  /** Requête de la liste pour une période (celle affichée par défaut), bornes calculées maintenant : les 30 derniers jours glissent. */
  function listQuery(shown: Period = period.value): ListQuery_Deserialize {
    return {
      accounts: prefs.value.accounts,
      filter: prefs.value.filter,
      mode: prefs.value.mode,
      keepThread: prefs.value.filter === 'unread' ? keepThread.value : keptUnread.value,
      unreadFirst: unreadFirst.value,
      ...(periodApplies.value ? periodBounds(shown, new Date()) : { since: null, until: null }),
      limit: LIST_LIMIT,
    }
  }

  async function refresh() {
    const current = ++lastRefresh
    try {
      const accountIds = prefs.value.accounts
      const kept = keptUnread.value
      const query = listQuery()
      const [list, count, perMonth, unread, perAccount] = await Promise.all([
        commands.listRows(query),
        commands.countRows(query),
        commands.monthCounts(query),
        commands.unreadCount(accountIds),
        commands.unreadByAccount(),
      ])
      if (current !== lastRefresh) return
      rows.value = list
      total.value = count
      months.value = perMonth
      rowsKept.value = kept
      unreadCount.value = unread
      unreadByAccount.value = perAccount
      error.value = null
    }
    catch (e) {
      if (current === lastRefresh) error.value = String(e)
    }
  }

  // Les 30 derniers jours glissent à minuit, même sans nouveau mail : la liste suit la barre.
  watch(useNow(), () => {
    if (ready.value && period.value.kind === 'recent' && periodApplies.value) void refresh()
  })

  // Un événement par dossier synchronisé : on regroupe les relectures.
  const refreshSoon = useDebounceFn(refresh, 80)

  // Le fil maintenu change l'ordre de la liste triée : elle se relit, même si le fil ouvert ensuite ne change rien au cache.
  watch(keptUnread, () => {
    if (unreadFirst.value) void refresh()
  })

  async function refreshAccounts() {
    const [list, groupList, addressList] = await Promise.all([commands.listAccounts(), commands.listGroups(), commands.listAccountAddresses()])
    accounts.value = list
    groups.value = groupList
    addresses.value = addressList
  }

  // Sauvegardes en série : en parallèle, une ancienne pourrait finir après la nouvelle et l'écraser.
  let saving: Promise<unknown> = Promise.resolve()

  function queued<T>(task: () => Promise<T>): Promise<T> {
    const next = saving
      .catch(() => {}) // un échec précédent ne bloque pas la file
      .then(task)
    saving = next
    return next
  }

  /** Augmente à chaque changement de la sélection des comptes. */
  let selectionVersion = 0

  function savePrefs(patch: Partial<Prefs_Serialize>): Promise<void> {
    if ('accounts' in patch) selectionVersion++
    prefs.value = { ...prefs.value, ...patch }
    if ('language' in patch) void applyLanguage(patch.language)
    return queued(() => commands.setPrefs({ ...prefs.value })).then(() => {})
  }

  /** Numéro de la dernière langue demandée : une réponse plus ancienne sur la langue du système ne l'écrase pas. */
  let languageRequests = 0

  /** Langue de l'interface : imposée, sinon celle du système, que Rust connaît mieux que la webview. */
  async function applyLanguage(pref: LanguagePref | undefined) {
    const request = ++languageRequests
    try {
      const lang = pref === 'fr' || pref === 'en' ? pref : await commands.systemLanguage()
      if (request === languageRequests) setLang(lang)
    }
    catch {
      // La langue en cours reste.
    }
  }

  /** Retrait côté backend, qui nettoie aussi la sélection des comptes enregistrée. Dans la file des sauvegardes, pour qu'une sauvegarde plus ancienne ne la réécrive pas. */
  async function afterRemoval(removed: number[], remove: () => Promise<unknown>) {
    const version = selectionVersion
    await queued(async () => {
      await remove()
      // Tout de suite : après la prochaine attente, l'identifiant peut déjà désigner un nouveau compte.
      forgetSyncState(removed)
      const stored = await commands.getPrefs()
      // Vérifié après la relecture : l'utilisateur a pu changer sa sélection pendant les deux attentes.
      if (version === selectionVersion) {
        prefs.value = { ...prefs.value, accounts: stored.accounts }
        return
      }
      // Sélection choisie pendant le retrait : on la garde, sans les comptes retirés. Sa sauvegarde, en attente derrière, l'enregistrera.
      const selection = prefs.value.accounts
      const kept = selection?.filter(id => !removed.includes(id)) ?? null
      prefs.value = { ...prefs.value, accounts: kept?.length === 0 && selection?.length ? null : kept }
    })
    await refresh()
  }

  /** Relit la liste tout de suite : l'enregistrement peut attendre la fin d'un lot de synchro. */
  async function applyPrefs(patch: Partial<Prefs_Serialize>) {
    const saved = savePrefs(patch)
    await Promise.all([refresh(), saved])
  }

  async function setFilter(filter: ListFilter) {
    await applyPrefs({ filter })
  }

  async function setAccounts(selection: number[] | null) {
    await applyPrefs({ accounts: selection })
  }

  async function setMode(mode: ListMode) {
    await applyPrefs({ mode })
  }

  async function setPeriod(shown: Period) {
    period.value = shown
    await refresh()
  }

  /** Lignes qu'afficherait une autre période, sans la limite. */
  function countPeriod(shown: Period): Promise<number> {
    return commands.countRows(listQuery(shown))
  }

  async function setUnreadFirst(unreadFirst: boolean) {
    await applyPrefs({ unreadFirst })
  }

  /** Synchronise tout de suite les comptes donnés, tous par défaut. */
  async function syncNow(ids: number[] | null = null) {
    await commands.syncNow(ids)
  }

  async function loadDemo() {
    await commands.loadDemo()
  }

  /** SQLite peut réattribuer l'identifiant d'un compte retiré : rien de son état de synchro ne doit rester. */
  function forgetSyncState(ids: number[]) {
    const keep = <T>(record: Record<number, T>) =>
      Object.fromEntries(Object.entries(record).filter(([id]) => !ids.includes(Number(id)))) as Record<number, T>
    syncErrors.value = keep(syncErrors.value)
    lastSynced.value = keep(lastSynced.value)
    syncing.value = new Set([...syncing.value].filter(id => !ids.includes(id)))
  }

  async function removeAccount(id: number) {
    // La relecture déclenchée par accountsChanged a pu partir avec l'ancienne sélection : afterRemoval relit après.
    await afterRemoval([id], () => commands.removeAccount(id))
  }

  async function clearDemo() {
    const demo = accounts.value.filter(a => a.kind === 'demo').map(a => a.id)
    await afterRemoval(demo, () => commands.clearDemo())
  }

  const unlisteners: UnlistenFn[] = []

  async function init() {
    if (ready.value) return

    // Écouteurs posés avant la lecture initiale, la synchro tourne déjà : pendant la lecture, on note seulement qu'il faudra relire.
    let loaded = false
    let missedMail = false
    let missedAccounts = false
    // Comptes dont un événement est plus récent que l'état relu au backend : un début de passe ne remplace que `syncing`, une fin de passe remplace tout.
    const startSeen = new Set<number>()
    const endSeen = new Set<number>()

    unlisteners.push(
      await events.mailChanged.listen(() => {
        if (loaded) refreshSoon()
        else missedMail = true
      }),
      await events.accountsChanged.listen(async () => {
        if (!loaded) {
          missedAccounts = true
          return
        }
        await refreshAccounts()
        await refresh()
      }),
      await events.mailboxReplaced.listen(({ payload }) => {
        replacedMailboxes.value = { ...replacedMailboxes.value, [payload.accountId]: (replacedMailboxes.value[payload.accountId] ?? 0) + 1 }
      }),
      await events.syncStatus.listen(({ payload }) => {
        const next = new Set(syncing.value)
        if (payload.syncing) next.add(payload.accountId)
        else next.delete(payload.accountId)
        syncing.value = next
        // Une passe qui démarre ne dit rien de l'erreur de la précédente.
        if (payload.syncing) {
          startSeen.add(payload.accountId)
          return
        }
        endSeen.add(payload.accountId)
        if (!payload.error) lastSynced.value = { ...lastSynced.value, [payload.accountId]: Date.now() }
        const { [payload.accountId]: _previous, ...others } = syncErrors.value
        syncErrors.value = payload.error ? { ...others, [payload.accountId]: payload.error } : others
      }),
    )

    prefs.value = await commands.getPrefs()
    await applyLanguage(prefs.value.language)
    // Ce qui est arrivé avant ces écouteurs (passes lancées au démarrage, trousseau…) n'est connu que du backend.
    for (const [key, state] of Object.entries(await commands.syncStates())) {
      const id = Number(key)
      if (endSeen.has(id)) continue
      if (state.syncing && !startSeen.has(id)) syncing.value = new Set([...syncing.value, id])
      if (state.error) syncErrors.value = { ...syncErrors.value, [id]: state.error }
      if (state.lastSynced !== null) lastSynced.value = { ...lastSynced.value, [id]: state.lastSynced }
    }
    await refreshAccounts()
    await refresh()
    loaded = true
    ready.value = true

    if (missedAccounts) await refreshAccounts()
    if (missedAccounts || missedMail) await refresh()
  }

  function dispose() {
    unlisteners.splice(0).forEach(unlisten => unlisten())
    ready.value = false
  }

  /** Identité de la boîte d'un compte : les identifiants SQLite se réutilisent, d'un compte retiré à un autre comme d'une boîte remplacée à la suivante. */
  function mailboxKey(account: Account_Serialize): string {
    return `${account.kind}:${account.email}:${replacedMailboxes.value[account.id] ?? 0}`
  }

  return {
    ready, error, prefs, accounts, groups, addresses, unreadByAccount, replacedMailboxes, mailboxKey, rows, period, total, months, periodApplies, unreadCount, syncing, syncErrors, lastSynced, keepThread,
    hasAccounts, hasDemo, selectedAccounts, myEmails, sections,
    init, dispose, refresh, setFilter, setAccounts, setMode, setUnreadFirst, setPeriod, countPeriod, loadDemo, syncNow, clearDemo, removeAccount, savePrefs,
  }
})
