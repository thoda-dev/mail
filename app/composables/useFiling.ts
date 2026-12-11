import type { MessageSummary_Serialize, ThreadView_Serialize } from '~/bindings'

/** Actions de rangement de l'interface : confirmation, puis rangement, puis message de réussite ou d'erreur. */
export function useFiling() {
  const filing = useFilingStore()
  const mail = useMailStore()
  const confirm = useConfirm()
  const toast = useToast()

  const accountLabel = (accountId: number) => mail.accounts.find(a => a.id === accountId)?.label ?? 'ce compte'

  async function run(action: () => Promise<unknown>, done: string, icon: string) {
    try {
      await action()
      toast.add({ title: done, icon })
    }
    catch (e) {
      toast.add({ title: 'Rangement impossible', description: String(e), color: 'error', icon: 'i-lucide-circle-alert' })
    }
  }

  async function archiveThread(thread: ThreadView_Serialize) {
    const ok = await confirm({
      title: 'Archiver ce fil ?',
      description: `Ses messages quittent la boîte de réception de ${accountLabel(thread.accountId)} pour ses archives, sur le serveur aussi. Tes réponses restent dans Envoyés. Le filtre Archivés le retrouve.`,
      confirmLabel: 'Archiver',
    })
    if (ok) await run(() => filing.fileThread(thread, 'archive'), 'Fil archivé', 'i-lucide-archive')
  }

  async function restoreThread(thread: ThreadView_Serialize) {
    await run(() => filing.fileThread(thread, 'inbox'), 'Fil remis dans la boîte de réception', 'i-lucide-inbox')
  }

  async function spamThread(thread: ThreadView_Serialize) {
    const ok = await confirm({
      title: 'Signaler ce fil comme spam ?',
      description: `Ses messages reçus partent dans le spam de ${accountLabel(thread.accountId)}, sur le serveur aussi. Tes réponses restent dans Envoyés.`,
      confirmLabel: 'Signaler comme spam',
      color: 'error',
    })
    if (ok) await run(() => filing.fileThread(thread, 'junk'), 'Fil signalé comme spam', 'i-lucide-shield-alert')
  }

  async function archiveMessage(message: MessageSummary_Serialize) {
    const ok = await confirm({
      title: 'Archiver ce message ?',
      description: 'Il quitte la boîte de réception pour les archives, sur le serveur aussi. Le reste du fil ne bouge pas.',
      confirmLabel: 'Archiver',
    })
    if (ok) await run(() => filing.fileMessage(message, 'archive'), 'Message archivé', 'i-lucide-archive')
  }

  async function restoreMessage(message: MessageSummary_Serialize) {
    await run(() => filing.fileMessage(message, 'inbox'), 'Message remis dans la boîte de réception', 'i-lucide-inbox')
  }

  async function spamMessage(message: MessageSummary_Serialize) {
    const ok = await confirm({
      title: 'Signaler ce message comme spam ?',
      description: 'Il part dans le spam, sur le serveur aussi. Le reste du fil ne bouge pas.',
      confirmLabel: 'Signaler comme spam',
      color: 'error',
    })
    if (ok) await run(() => filing.fileMessage(message, 'junk'), 'Message signalé comme spam', 'i-lucide-shield-alert')
  }

  async function blockSender(address: string) {
    const ok = await confirm({
      title: `Bloquer ${address} ?`,
      description: 'Ses messages, ceux déjà reçus comme les prochains, partiront dans le spam de tous tes comptes. Tu pourras le débloquer depuis la palette (⌘K).',
      confirmLabel: 'Bloquer',
      color: 'error',
    })
    if (ok) await run(() => filing.block(address), `${address} est bloqué`, 'i-lucide-ban')
  }

  return { archiveThread, restoreThread, spamThread, archiveMessage, restoreMessage, spamMessage, blockSender }
}
