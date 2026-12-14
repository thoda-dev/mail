import { commands, events } from '~/bindings'
import { t } from '~/i18n'
import { unsavedWarning } from '~/stores/composer'
import type { UpdateStatus } from '~/bindings'

/** Notifications des mises à jour, vérifiées et téléchargées par Rust en tâche de fond. */
export const useUpdates = createSharedComposable(() => {
  const toast = useToast()
  const confirm = useConfirm()
  const status = ref<UpdateStatus | null>(null)
  // « À jour » et les erreurs ne s'affichent que pour une vérification demandée.
  let manual = false
  let announced: string | null = null

  function onStatus(next: UpdateStatus) {
    status.value = next

    // Mise à jour annoncée devenue caduque (canal changé…) : un redémarrage n'installerait rien.
    if (announced && !(next.state === 'ready' && next.version === announced)) {
      toast.remove('update-ready')
      announced = null
    }

    if (next.state === 'ready' && !announced) {
      announced = next.version
      toast.add({
        id: 'update-ready',
        title: t('app.updates.ready', { version: next.version }),
        description: t('app.updates.readyDescription'),
        icon: 'i-lucide-circle-check',
        duration: 0,
        actions: [{ label: t('app.updates.restartNow'), color: 'primary', onClick: restart }],
      })
    }
    else if (manual && next.state === 'upToDate') {
      toast.add({ title: t('app.updates.upToDate'), icon: 'i-lucide-check' })
    }
    else if (manual && next.state === 'failed') {
      toast.add({ title: t('app.updates.checkFailed'), description: next.message, color: 'error', icon: 'i-lucide-circle-alert' })
    }
    if (next.state !== 'checking' && next.state !== 'downloading') manual = false
  }

  /** Version téléchargée, prête à s'installer. */
  const ready = computed(() => status.value?.state === 'ready' ? status.value.version : null)

  async function restart() {
    // Le redémarrage ne passe pas par la fermeture habituelle : les brouillons se rangent d'abord.
    const unsaved = await useComposerStore().flushDrafts().catch(() => 1)
    if (unsaved && !(await confirm({ title: t('app.updates.restartTitle'), description: unsavedWarning(unsaved), confirmLabel: t('app.updates.restartAnyway'), color: 'error' }))) return
    commands.restartToUpdate().catch((e) => {
      toast.add({ title: t('app.updates.installFailed'), description: String(e), color: 'error', icon: 'i-lucide-circle-alert' })
    })
  }

  async function check() {
    manual = true
    await commands.checkForUpdates().catch(() => {})
  }

  if (inTauri) {
    events.updateStatus.listen(({ payload }) => onStatus(payload))
  }

  return { status, ready, check, restart }
})
