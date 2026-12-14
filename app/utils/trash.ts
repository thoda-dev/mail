/** Un fil se supprime s'il lui reste un message hors de la corbeille : ouvert depuis `dans:corbeille`, il peut n'y avoir que des messages déjà supprimés. */
export function deletable(thread: { messages: { inTrash: boolean }[] }): boolean {
  return thread.messages.some(m => !m.inTrash)
}
