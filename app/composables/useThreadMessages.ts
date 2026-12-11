import { onScopeDispose, ref, watch } from 'vue'
import type { UnlistenFn } from '@tauri-apps/api/event'
import { commands, events } from '~/bindings'
import type { MessageSummary_Serialize } from '~/bindings'

type ThreadRow = { threadId: number, date: number, messageCount: number }

/** Messages d'un fil déplié dans la liste, rechargés quand le fil change : message ajouté ou retiré, corps téléchargé… */
export function useThreadMessages(row: () => ThreadRow, expanded: () => boolean) {
  const messages = ref<MessageSummary_Serialize[]>([])
  // Une réponse arrivée après une plus récente ne doit rien afficher.
  let generation = 0

  async function reload() {
    const current = ++generation
    if (!expanded()) return
    const thread = await commands.openThread(row().threadId, null).catch(() => null)
    if (thread && current === generation) messages.value = thread.messages
  }

  watch([expanded, () => row().threadId, () => row().date, () => row().messageCount], reload, { immediate: true })

  // Un aperçu qui change (corps téléchargé à l'ouverture) ne se voit qu'à l'événement du fil.
  let unlisten: UnlistenFn | undefined
  let disposed = false
  void events.mailChanged.listen(({ payload }) => {
    if (expanded() && payload.threadIds.includes(row().threadId)) void reload()
  }).then((stop) => {
    if (disposed) stop()
    else unlisten = stop
  })
  onScopeDispose(() => {
    disposed = true
    unlisten?.()
  })

  return messages
}
