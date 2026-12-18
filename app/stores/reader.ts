import { computed, ref, watch } from 'vue'
import { defineStore } from 'pinia'
import type { UnlistenFn } from '@tauri-apps/api/event'
import { commands, events } from '~/bindings'
import type { ThreadView_Serialize, ViewMode } from '~/bindings'
import { useComposerStore } from './composer'
import { useMailStore } from './mail'
import { t } from '~/i18n'

/** Fil ouvert dans le drawer de lecture. */
export const useReaderStore = defineStore('reader', () => {
  const mail = useMailStore()
  const thread = ref<ThreadView_Serialize | null>(null)
  /** Message mis en avant : celui cliqué, sinon le plus récent. */
  const focusId = ref<number | null>(null)
  /** Augmente à chaque demande d'ouverture : le drawer recentre le message ciblé, même s'il l'était déjà. */
  const focusRequests = ref(0)
  const error = ref<string | null>(null)

  /** Le fil que l'utilisateur voit : pendant la rédaction d'un nouveau message, le fil resté ouvert derrière est masqué, et les raccourcis ne doivent pas agir dessus. */
  const shownThread = computed(() => (useComposerStore().composingNew ? null : thread.value))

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
  /** Le fil affiché se marque lu à chaque chargement, sauf si l'utilisateur vient d'y remettre du non lu : jusqu'à sa prochaine ouverture. */
  let markOnLoad = true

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
      if (markOnLoad && loaded.messages.some(m => m.unread)) await commands.markThreadRead(id)
    }
    return loaded
  }

  async function open(id: number, messageId: number | null = null) {
    useComposerStore().closeNew()
    const current = ++generation
    // Le fil affiché, s'il reste ouvert faute de pouvoir ouvrir celui-ci, garde son message révélé et son non-lu.
    const before = { revealed, markOnLoad }
    const keepBefore = () => {
      revealed = before.revealed
      markOnLoad = before.markOnLoad
    }
    requested = id
    revealed = messageId
    markOnLoad = true
    mail.keepThread = id
    error.value = null
    try {
      const loaded = await load(id)
      if (current !== generation) return
      if (!loaded) {
        if (requested !== id) keepBefore()
        return
      }
      focusId.value = messageId ?? loaded.messages.at(-1)?.id ?? null
      focusRequests.value++
    }
    catch (e) {
      if (current !== generation) return
      error.value = t('reader.drawer.threadFailed', { error: String(e) })
      // Le fil affiché, s'il y en a un, reste le fil ouvert.
      requested = thread.value?.id ?? null
      mail.keepThread = requested
      keepBefore()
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

  /** Marque le fil affiché (`messageId` nul), message révélé par la recherche compris, ou un de ses messages, lu ou non lu. Remis en non lu, il le reste tant que le fil est ouvert, sauf si tout le fil est relu. */
  async function setUnread(messageId: number | null, unread: boolean) {
    const shown = thread.value
    if (!shown) return
    // Relire un seul message ne relit pas les autres messages remis en non lu.
    if (unread) markOnLoad = false
    else if (messageId === null) markOnLoad = true
    await commands.setUnread(shown.id, messageId, unread, revealed)
  }

  /** Marque un fil (`messageId` nul) ou un de ses messages depuis la liste, sans l'ouvrir. S'il est ouvert, le marquage passe par la lecture. */
  async function markThread(threadId: number, messageId: number | null, unread: boolean) {
    if (thread.value?.id === threadId) await setUnread(messageId, unread)
    else await commands.setUnread(threadId, messageId, unread, null)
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
    // Boîte du compte remplacée : son fil n'existe plus, et son identifiant pourra désigner un fil de la nouvelle boîte. Un fil encore en chargement est d'un compte inconnu : abandonné aussi.
    unlisteners.push(await events.mailboxReplaced.listen(({ payload }) => {
      const loading = requested !== null && thread.value?.id !== requested
      if (thread.value?.accountId === payload.accountId || loading) void close()
    }))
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

  return { thread, shownThread, focusId, focusRequests, error, viewMode, open, close, setUnread, markThread, setViewMode, init, dispose }
})
