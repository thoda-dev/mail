import { t } from '~/i18n'

/** Transférer un message depuis l'interface : la rédaction s'ouvre, ou une erreur s'affiche. */
export function useForward() {
  const composer = useComposerStore()
  const reader = useReaderStore()
  const toast = useToast()

  async function forward(message: number) {
    try {
      await composer.forward(message)
    }
    catch (e) {
      toast.add({ title: t('reader.message.forwardFailed'), description: String(e), color: 'error', icon: 'i-lucide-circle-alert' })
    }
  }

  /** Le message affiché dans le fil ouvert : celui mis en avant, sinon le plus récent. Aucun pendant la rédaction d'un nouveau message. */
  function shown(): number | null {
    const messages = reader.shownThread?.messages ?? []
    return messages.find(m => m.id === reader.focusId)?.id ?? messages.at(-1)?.id ?? null
  }

  return { forward, shown }
}
