import type { DropdownMenuItem } from '@nuxt/ui'
import type { MessageSummary_Serialize, ThreadView_Serialize } from '~/bindings'
import { t } from '~/i18n'

/** Actions sur un fil ou un message, pour les menus (clic droit dans la liste, menu d'un message) : transférer, lu / non lu, archiver, supprimer, spam. */
export function useMailActions() {
  const filing = useFiling()
  const reader = useReaderStore()
  const forwarding = useForward()

  function messageItems(threadId: number, m: MessageSummary_Serialize): DropdownMenuItem[] {
    const items: DropdownMenuItem[] = [
      { label: t('reader.message.forward'), icon: 'i-lucide-forward', kbds: ['F'], onSelect: () => forwarding.forward(m.id) },
      m.unread
        ? { label: t('reader.message.markRead'), icon: 'i-lucide-mail-open', onSelect: () => reader.markThread(threadId, m.id, false) }
        : { label: t('reader.message.markUnread'), icon: 'i-lucide-mail', onSelect: () => reader.markThread(threadId, m.id, true) },
    ]
    if (m.inTrash) items.push({ label: t('reader.message.restoreFromTrash'), icon: 'i-lucide-inbox', onSelect: () => filing.restoreFromTrash(m) })
    else if (m.archived) items.push({ label: t('reader.message.restore'), icon: 'i-lucide-inbox', onSelect: () => filing.restoreMessage(m) })
    else if (m.inInbox) items.push({ label: t('reader.message.archive'), icon: 'i-lucide-archive', onSelect: () => filing.archiveMessage(m) })
    if (!m.inTrash) items.push({ label: t('reader.message.delete'), icon: 'i-lucide-trash-2', onSelect: () => filing.deleteMessage(m) })
    if (!m.fromMe) {
      items.push({ label: t('reader.message.spam'), icon: 'i-lucide-shield-alert', onSelect: () => filing.spamMessage(m) })
      items.push({ label: t('reader.message.block', { address: m.from.email }), icon: 'i-lucide-ban', onSelect: () => filing.blockSender(m.from.email) })
    }
    return items
  }

  /** Fil entier : on transfère son dernier message reçu (le dernier tout court s'il n'y a que les miens). */
  function threadItems(thread: ThreadView_Serialize): DropdownMenuItem[] {
    const last = thread.messages.filter(m => !m.fromMe).at(-1) ?? thread.messages.at(-1)
    const unread = thread.messages.some(m => m.unread)
    const items: DropdownMenuItem[] = []
    if (last) items.push({ label: t('reader.message.forward'), icon: 'i-lucide-forward', onSelect: () => forwarding.forward(last.id) })
    items.push(unread
      ? { label: t('reader.drawer.markRead'), icon: 'i-lucide-mail-open', onSelect: () => reader.markThread(thread.id, null, false) }
      : { label: t('reader.drawer.markUnread'), icon: 'i-lucide-mail', onSelect: () => reader.markThread(thread.id, null, true) })
    if (thread.archived) items.push({ label: t('reader.drawer.restore'), icon: 'i-lucide-inbox', onSelect: () => filing.restoreThread(thread) })
    else if (thread.inInbox) items.push({ label: t('reader.drawer.archiveThread'), icon: 'i-lucide-archive', onSelect: () => filing.archiveThread(thread) })
    if (deletable(thread)) items.push({ label: t('reader.drawer.deleteThread'), icon: 'i-lucide-trash-2', onSelect: () => filing.deleteThread(thread) })
    if (thread.messages.some(m => !m.fromMe)) items.push({ label: t('reader.drawer.spamThread'), icon: 'i-lucide-shield-alert', onSelect: () => filing.spamThread(thread) })
    return items
  }

  return { messageItems, threadItems }
}
