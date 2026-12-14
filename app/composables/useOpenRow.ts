import type { ListRow_Serialize } from '~/bindings'
import { t } from '~/i18n'

/** Ouvre une ligne de la liste : le fil dans la lecture, ou, dans le filtre Brouillons, la rédaction du brouillon. Une réponse en brouillon s'ouvre dans son fil, qui la reprend. */
export function useOpenRow() {
  const mail = useMailStore()
  const reader = useReaderStore()
  const composer = useComposerStore()
  const toast = useToast()

  return async function openRow(row: Pick<ListRow_Serialize, 'threadId' | 'messageId' | 'messageCount' | 'draftId'>, messageId: number | null = row.messageId) {
    if (mail.prefs.filter !== 'drafts' || row.messageId === null) {
      await reader.open(row.threadId, messageId)
      return
    }
    if (row.messageCount > 0) {
      // Le fil reprend ce brouillon-là, même s'il en a de plus récents.
      if (row.draftId) composer.chosenReply = { threadId: row.threadId, draft: { message: row.messageId, draftId: row.draftId } }
      await reader.open(row.threadId)
      return
    }
    try {
      await composer.resumeNew(row.messageId, row.draftId)
    }
    catch (e) {
      toast.add({ title: t('reader.drawer.draftNotResumed'), description: String(e), color: 'error', icon: 'i-lucide-circle-alert' })
    }
  }
}
