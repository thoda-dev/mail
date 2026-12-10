import { computed, ref } from 'vue'
import { defineStore } from 'pinia'
import { useDebounceFn } from '@vueuse/core'
import type { UnlistenFn } from '@tauri-apps/api/event'
import { commands, events } from '~/bindings'
import type { Account_Serialize, ListMode, ListRow_Serialize, Prefs_Serialize } from '~/bindings'

/**
 * État de l'écran principal. Le cache SQLite (côté Rust) est la seule source de vérité :
 * on relit la liste à chaque événement `mailChanged`, jamais par polling.
 */
export const useMailStore = defineStore('mail', () => {
  const ready = ref(false)
  const error = ref<string | null>(null)
  const prefs = ref<Prefs_Serialize>({
    accounts: null,
    unreadOnly: false,
    mode: 'threads',
    drawerWidth: 560,
    drawerPinned: false,
    updateChannel: 'stable',
  })
  const accounts = ref<Account_Serialize[]>([])
  const rows = ref<ListRow_Serialize[]>([])
  const unreadCount = ref(0)
  const syncing = ref(new Set<number>())

  const hasAccounts = computed(() => accounts.value.length > 0)
  const hasDemo = computed(() => accounts.value.some(a => a.kind === 'demo'))
  const selectedAccounts = computed(() => {
    const ids = prefs.value.accounts
    return ids ? accounts.value.filter(a => ids.includes(a.id)) : accounts.value
  })

  // Numéro de la dernière relecture lancée : une relecture plus ancienne qui répond
  // en retard ne doit pas écraser un résultat plus récent.
  let lastRefresh = 0

  async function refresh() {
    const current = ++lastRefresh
    try {
      const accountIds = prefs.value.accounts
      const [list, unread] = await Promise.all([
        commands.listRows({
          accounts: accountIds,
          unreadOnly: prefs.value.unreadOnly,
          mode: prefs.value.mode,
          keepThread: null,
          limit: 500,
        }),
        commands.unreadCount(accountIds),
      ])
      if (current !== lastRefresh) return
      rows.value = list
      unreadCount.value = unread
      error.value = null
    }
    catch (e) {
      if (current === lastRefresh) error.value = String(e)
    }
  }

  // Une synchro émet un événement par dossier : on regroupe les relectures.
  const refreshSoon = useDebounceFn(refresh, 80)

  async function refreshAccounts() {
    accounts.value = await commands.listAccounts()
  }

  // Les sauvegardes passent l'une après l'autre : envoyées en parallèle, une ancienne
  // pourrait terminer après la nouvelle (plusieurs connexions SQLite côté Rust) et
  // rétablir un choix déjà remplacé au prochain lancement.
  let saving: Promise<unknown> = Promise.resolve()

  function savePrefs(patch: Partial<Prefs_Serialize>): Promise<void> {
    prefs.value = { ...prefs.value, ...patch }
    const next = saving
      .catch(() => {}) // un échec précédent ne bloque pas la file
      .then(() => commands.setPrefs({ ...prefs.value }))
      .then(() => {})
    saving = next
    return next
  }

  async function setUnreadOnly(unreadOnly: boolean) {
    await savePrefs({ unreadOnly })
    await refresh()
  }

  async function setMode(mode: ListMode) {
    await savePrefs({ mode })
    await refresh()
  }

  async function loadDemo() {
    await commands.loadDemo()
  }

  async function clearDemo() {
    await commands.clearDemo()
    prefs.value = await commands.getPrefs()
  }

  const unlisteners: UnlistenFn[] = []

  async function init() {
    if (ready.value) return

    // Les écouteurs passent avant la lecture initiale : la synchro tourne déjà
    // (THODA_DEMO, comptes existants) et ses événements ne doivent pas se perdre.
    // Pendant la lecture, on note seulement qu'il faudra relire.
    let loaded = false
    let missedMail = false
    let missedAccounts = false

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
      await events.syncStatus.listen(({ payload }) => {
        const next = new Set(syncing.value)
        if (payload.syncing) next.add(payload.accountId)
        else next.delete(payload.accountId)
        syncing.value = next
      }),
    )

    prefs.value = await commands.getPrefs()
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

  return {
    ready, error, prefs, accounts, rows, unreadCount, syncing,
    hasAccounts, hasDemo, selectedAccounts,
    init, dispose, refresh, setUnreadOnly, setMode, loadDemo, clearDemo, savePrefs,
  }
})
