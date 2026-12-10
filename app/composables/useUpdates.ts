import { commands, events } from '~/bindings'
import type { UpdateStatus } from '~/bindings'

/**
 * Mises à jour automatiques : Rust vérifie et télécharge en tâche de fond,
 * on affiche seulement une notification discrète quand la mise à jour est prête.
 */
export const useUpdates = createSharedComposable(() => {
  const toast = useToast()
  const status = ref<UpdateStatus | null>(null)
  // Les messages « à jour » et les erreurs ne s'affichent que pour une vérification demandée.
  let manual = false

  // Version annoncée par la notification « prête », encore affichée.
  let announced: string | null = null

  function onStatus(next: UpdateStatus) {
    status.value = next

    // La mise à jour annoncée n'est plus d'actualité (canal changé, nouvelle vérification) :
    // on retire sa notification pour ne pas proposer un redémarrage qui n'installerait rien.
    if (announced && !(next.state === 'ready' && next.version === announced)) {
      toast.remove('update-ready')
      announced = null
    }

    if (next.state === 'ready' && !announced) {
      announced = next.version
      toast.add({
        id: 'update-ready',
        title: `Thoda Mail ${next.version} est prêt`,
        description: 'La mise à jour s’installera à la fermeture de l’appli.',
        icon: 'i-lucide-circle-check',
        duration: 0,
        actions: [{ label: 'Redémarrer maintenant', color: 'primary', onClick: () => { commands.restartToUpdate() } }],
      })
    }
    else if (manual && next.state === 'upToDate') {
      toast.add({ title: 'Thoda Mail est à jour', icon: 'i-lucide-check' })
    }
    else if (manual && next.state === 'failed') {
      toast.add({ title: 'Impossible de vérifier les mises à jour', description: next.message, color: 'error', icon: 'i-lucide-circle-alert' })
    }
    if (next.state !== 'checking' && next.state !== 'downloading') manual = false
  }

  async function check() {
    manual = true
    await commands.checkForUpdates().catch(() => {})
  }

  if (inTauri) {
    events.updateStatus.listen(({ payload }) => onStatus(payload))
  }

  return { status, check }
})
