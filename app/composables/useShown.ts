import type { Shown } from '~/utils/listNavigation'

/** Ce que montre la lecture. Dans les Brouillons, c'est le brouillon en rédaction, nouveau message ou réponse, que la liste sélectionne : pas le fil ouvert avant, ni le premier brouillon du fil. */
export function useShown() {
  const mail = useMailStore()
  const reader = useReaderStore()
  const composer = useComposerStore()

  return computed<Shown>(() => {
    const thread = reader.thread ? { threadId: reader.thread.id, messageId: reader.focusId } : null
    if (mail.prefs.filter !== 'drafts') return { thread }
    if (composer.composingNew) return { thread, draft: composer.fresh?.draftId ?? null }
    const reply = composer.shownReply ? composer.replies[composer.shownReply]?.draftId : null
    return reply ? { thread, draft: reply } : { thread }
  })
}
