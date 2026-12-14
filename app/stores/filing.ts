import { ref } from 'vue'
import { defineStore } from 'pinia'
import { commands } from '~/bindings'
import type { Destination, MessageSummary_Serialize, ThreadView_Serialize } from '~/bindings'
import { useReaderStore } from './reader'

/** Ranger : archiver, remettre dans la boîte de réception, signaler comme spam, supprimer, bloquer un expéditeur. La confirmation est demandée par l'interface. */
export const useFilingStore = defineStore('filing', () => {
  const reader = useReaderStore()
  /** Expéditeurs bloqués, par ordre alphabétique. */
  const blocked = ref<string[]>([])

  /** Range tout le fil. Archivé, signalé ou supprimé, il quitte la lecture. */
  async function fileThread(thread: ThreadView_Serialize, to: Destination) {
    await commands.moveMessages(thread.messages.map(m => m.id), to)
    if (to !== 'inbox' && reader.thread?.id === thread.id) await reader.close()
  }

  async function fileMessage(message: MessageSummary_Serialize, to: Destination) {
    await commands.moveMessages([message.id], to)
  }

  /** Remet un message supprimé dans la boîte de réception. */
  async function restoreFromTrash(message: MessageSummary_Serialize) {
    await commands.restoreFromTrash([message.id])
  }

  async function loadBlocked() {
    blocked.value = await commands.blockedSenders()
  }

  async function block(address: string) {
    await commands.blockSender(address)
    await loadBlocked()
  }

  async function unblock(address: string) {
    await commands.unblockSender(address)
    await loadBlocked()
  }

  return { blocked, fileThread, fileMessage, restoreFromTrash, loadBlocked, block, unblock }
})
