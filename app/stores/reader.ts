import { computed, ref, watch } from 'vue'
import { defineStore } from 'pinia'
import type { UnlistenFn } from '@tauri-apps/api/event'
import { commands, events } from '~/bindings'
import type { ThreadView_Serialize, ViewMode } from '~/bindings'
import { useComposerStore } from './composer'
import { useMailStore } from './mail'

/** Fil ouvert dans le drawer de lecture. */
export const useReaderStore = defineStore('reader', () => {
  const mail = useMailStore()
  const thread = ref<ThreadView_Serialize | null>(null)
  /** Message mis en avant : celui cliqué, sinon le plus récent. */
  const focusId = ref<number | null>(null)
  /** Augmente à chaque demande d'ouverture : le drawer recentre le message ciblé, même s'il l'était déjà. */
  const focusRequests = ref(0)
  const error = ref<string | null>(null)

  const account = computed(() => mail.accounts.find(a => a.id === thread.value?.accountId))
  const viewMode = computed<ViewMode>(() => account.value?.viewMode ?? 'clean')

  // Une ouverture qui répond après une plus récente ne doit rien afficher.
  let generation = 0
  /** Fil demandé, affiché ou encore en chargement : seul son chargement peut s'afficher. */
  let requested: number | null = null
  /** Numéro du dernier chargement lancé, et du plus récent affiché : une réponse plus ancienne que celle affichée est périmée. */
  let loads = 0
  let shown = 0
  /** Message demandé à l'ouverture : affiché même s'il est masqué (spam, corbeille), comme un résultat de recherche. */
  let revealed: number | null = null

  async function load(id: number) {
    const current = generation
    const seq = ++loads
    const loaded = await commands.openThread(id, revealed)
    if (current !== generation || id !== requested) return null
    if (!mail.accounts.some(a => a.id === loaded.accountId)) {
      // Compte retiré pendant le chargement : le fil affiché, s'il y en a un, reste le fil ouvert.
      requested = thread.value?.id ?? null
      mail.keepThread = requested
      return null
    }
    if (seq > shown) {
      shown = seq
      thread.value = loaded
      if (loaded.messages.some(m => m.unread)) await commands.markThreadRead(id)
    }
    return loaded
  }

  async function open(id: number, messageId: number | null = null) {
    useComposerStore().closeNew()
    const current = ++generation
    requested = id
    revealed = messageId
    mail.keepThread = id
    error.value = null
    try {
      const loaded = await load(id)
      if (!loaded || current !== generation) return
      focusId.value = messageId ?? loaded.messages.at(-1)?.id ?? null
      focusRequests.value++
    }
    catch (e) {
      if (current !== generation) return
      error.value = `Ce fil n’a pas pu s’ouvrir (${e}).`
      // Le fil affiché, s'il y en a un, reste le fil ouvert.
      requested = thread.value?.id ?? null
      mail.keepThread = requested
    }
  }

  async function close() {
    generation++
    requested = null
    revealed = null
    thread.value = null
    focusId.value = null
    error.value = null
    mail.keepThread = null
    // En mode Non lus, le fil lu quitte la liste maintenant qu'il n'a plus le focus.
    await mail.refresh()
  }

  async function setViewMode(mode: ViewMode) {
    const id = thread.value?.accountId
    if (id === undefined) return
    mail.accounts = mail.accounts.map(a => (a.id === id ? { ...a, viewMode: mode } : a))
    await commands.setViewMode(id, mode)
  }

  // Compte retiré (ou données de démo effacées) pendant la lecture : son fil n'existe plus.
  watch(() => mail.accounts, (accounts) => {
    const id = thread.value?.accountId
    if (id !== undefined && !accounts.some(a => a.id === id)) void close()
  })

  const unlisteners: UnlistenFn[] = []

  async function init() {
    unlisteners.push(await events.mailChanged.listen(({ payload }) => {
      if (requested === null) return
      const shown = thread.value
      // Un fil touché puis réuni à un autre dans le même lot est encore cité, mais n'existe plus.
      if (payload.threadIds.includes(requested)) void load(requested).catch(() => shown && follow(shown))
      else if (shown?.id === requested && shown.accountId === payload.accountId) void follow(shown)
    }))
  }

  /** Fil affiché réuni à un autre par la synchro : seul le fil conservé est signalé, on le retrouve par un des messages affichés. */
  async function follow(shown: ThreadView_Serialize) {
    const message = shown.messages[0]
    if (!message) return
    const id = await commands.messageThread(message.id).catch(() => null)
    if (id === null || id === shown.id || requested !== shown.id) return
    requested = id
    mail.keepThread = id
    await load(id).catch(() => {})
  }

  function dispose() {
    unlisteners.splice(0).forEach(unlisten => unlisten())
  }

  return { thread, focusId, focusRequests, error, viewMode, open, close, setViewMode, init, dispose }
})
