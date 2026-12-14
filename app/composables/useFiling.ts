import type { MessageSummary_Serialize, ThreadView_Serialize } from '~/bindings'
import { t } from '~/i18n'

/** Actions de rangement de l'interface : confirmation, puis rangement, puis message de réussite ou d'erreur. */
export function useFiling() {
  const filing = useFilingStore()
  const mail = useMailStore()
  const confirm = useConfirm()
  const toast = useToast()

  const accountLabel = (accountId: number) => mail.accounts.find(a => a.id === accountId)?.label ?? t('reader.filing.thisAccount')

  async function run(action: () => Promise<unknown>, done: string, icon: string) {
    try {
      await action()
      toast.add({ title: done, icon })
    }
    catch (e) {
      toast.add({ title: t('reader.filing.failed'), description: String(e), color: 'error', icon: 'i-lucide-circle-alert' })
    }
  }

  async function archiveThread(thread: ThreadView_Serialize) {
    const ok = await confirm({
      title: t('reader.filing.archiveThreadTitle'),
      description: t('reader.filing.archiveThreadText', { account: accountLabel(thread.accountId) }),
      confirmLabel: t('reader.filing.archive'),
    })
    if (ok) await run(() => filing.fileThread(thread, 'archive'), t('reader.filing.threadArchived'), 'i-lucide-archive')
  }

  async function restoreThread(thread: ThreadView_Serialize) {
    await run(() => filing.fileThread(thread, 'inbox'), t('reader.filing.threadRestored'), 'i-lucide-inbox')
  }

  async function spamThread(thread: ThreadView_Serialize) {
    const ok = await confirm({
      title: t('reader.filing.spamThreadTitle'),
      description: t('reader.filing.spamThreadText', { account: accountLabel(thread.accountId) }),
      confirmLabel: t('reader.filing.spam'),
      color: 'error',
    })
    if (ok) await run(() => filing.fileThread(thread, 'junk'), t('reader.filing.threadSpammed'), 'i-lucide-shield-alert')
  }

  async function archiveMessage(message: MessageSummary_Serialize) {
    const ok = await confirm({
      title: t('reader.filing.archiveMessageTitle'),
      description: t('reader.filing.archiveMessageText'),
      confirmLabel: t('reader.filing.archive'),
    })
    if (ok) await run(() => filing.fileMessage(message, 'archive'), t('reader.filing.messageArchived'), 'i-lucide-archive')
  }

  async function restoreMessage(message: MessageSummary_Serialize) {
    await run(() => filing.fileMessage(message, 'inbox'), t('reader.filing.messageRestored'), 'i-lucide-inbox')
  }

  async function spamMessage(message: MessageSummary_Serialize) {
    const ok = await confirm({
      title: t('reader.filing.spamMessageTitle'),
      description: t('reader.filing.spamMessageText'),
      confirmLabel: t('reader.filing.spam'),
      color: 'error',
    })
    if (ok) await run(() => filing.fileMessage(message, 'junk'), t('reader.filing.messageSpammed'), 'i-lucide-shield-alert')
  }

  async function deleteThread(thread: ThreadView_Serialize) {
    const ok = await confirm({
      title: t('reader.filing.deleteThreadTitle'),
      description: t('reader.filing.deleteThreadText', { account: accountLabel(thread.accountId) }),
      confirmLabel: t('reader.filing.delete'),
      color: 'error',
    })
    if (ok) await run(() => filing.fileThread(thread, 'trash'), t('reader.filing.threadDeleted'), 'i-lucide-trash-2')
  }

  async function deleteMessage(message: MessageSummary_Serialize) {
    const ok = await confirm({
      title: t('reader.filing.deleteMessageTitle'),
      description: t('reader.filing.deleteMessageText'),
      confirmLabel: t('reader.filing.delete'),
      color: 'error',
    })
    if (ok) await run(() => filing.fileMessage(message, 'trash'), t('reader.filing.messageDeleted'), 'i-lucide-trash-2')
  }

  async function restoreFromTrash(message: MessageSummary_Serialize) {
    await run(() => filing.restoreFromTrash(message), t('reader.filing.messageUndeleted'), 'i-lucide-inbox')
  }

  async function blockSender(address: string) {
    const ok = await confirm({
      title: t('reader.filing.blockTitle', { address }),
      description: t('reader.filing.blockText'),
      confirmLabel: t('reader.filing.block'),
      color: 'error',
    })
    if (ok) await run(() => filing.block(address), t('reader.filing.blocked', { address }), 'i-lucide-ban')
  }

  return { archiveThread, restoreThread, spamThread, deleteThread, archiveMessage, restoreMessage, spamMessage, deleteMessage, restoreFromTrash, blockSender }
}
