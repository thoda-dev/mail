import { computed } from 'vue'
import { useComposerStore } from '~/stores/composer'
import { useMailStore } from '~/stores/mail'
import { useReaderStore } from '~/stores/reader'
import { shownOf } from '~/utils/listNavigation'

/** Ce que montre la lecture. Dans les Brouillons, c'est le brouillon en rédaction, nouveau message ou réponse, que la liste sélectionne : pas le fil ouvert avant, ni le premier brouillon du fil. */
export function useShown() {
  const mail = useMailStore()
  const reader = useReaderStore()
  const composer = useComposerStore()

  return computed(() => {
    // Pendant la rédaction d'un nouveau message, le fil resté ouvert derrière n'est pas affiché.
    const thread = reader.shownThread ? { threadId: reader.shownThread.id, messageId: reader.focusId } : null
    const reply = composer.shownReply ? composer.replies[composer.shownReply] : undefined
    const editing = composer.composingNew
      ? { draft: composer.fresh?.draftId ?? null }
      : reply ? { draft: reply.draftId } : null
    return shownOf({ drafts: mail.prefs.filter === 'drafts', thread, editing })
  })
}
