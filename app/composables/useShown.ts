/** Ce que montre la lecture. Dans les Brouillons, c'est le brouillon en rédaction, nouveau message ou réponse, que la liste sélectionne : pas le fil ouvert avant, ni le premier brouillon du fil. */
export function useShown() {
  const mail = useMailStore()
  const reader = useReaderStore()
  const composer = useComposerStore()

  return computed(() => {
    const thread = reader.thread ? { threadId: reader.thread.id, messageId: reader.focusId } : null
    const reply = composer.shownReply ? composer.replies[composer.shownReply] : undefined
    const editing = composer.composingNew
      ? { draft: composer.fresh?.draftId ?? null }
      : reply ? { draft: reply.draftId } : null
    return shownOf({ drafts: mail.prefs.filter === 'drafts', thread, editing })
  })
}
