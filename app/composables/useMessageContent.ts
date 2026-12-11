import { ref, watch } from 'vue'
import type { Ref } from 'vue'
import { commands } from '~/bindings'
import type { MessageContent_Serialize, ViewMode } from '~/bindings'

/** Contenu affiché d'un message, redemandé seulement quand le message, le mode ou l'autorisation des images distantes change. Un chargement échoué (hors ligne) ou incomplet est retenté au rechargement du fil, ou par `retry`. */
export function useMessageContent(message: () => { id: number, quoteInThread?: number | null }, mode: () => ViewMode, remoteImages: Ref<boolean>) {
  const id = () => message().id
  const quoted = () => message().quoteInThread != null
  const content = ref<MessageContent_Serialize | null>(null)
  const error = ref<string | null>(null)
  const loading = ref(false)
  // Une réponse arrivée après un changement de mode ou de message ne doit rien afficher.
  let generation = 0

  async function load() {
    const current = ++generation
    loading.value = true
    error.value = null
    try {
      const loaded = await commands.messageContent(id(), mode(), remoteImages.value)
      if (current === generation) content.value = loaded
    }
    catch (e) {
      if (current === generation) error.value = String(e)
    }
    finally {
      if (current === generation) loading.value = false
    }
  }

  // Sources séparées : un fil rechargé remplace les objets message sans rien changer à ces valeurs.
  watch([id, mode, remoteImages], load, { immediate: true })
  // Le fil rechargé remplace l'objet message : seul un chargement en échec, ou affiché depuis un cache incomplet, est retenté. Un message où la synchro vient de trouver (ou de perdre) une citation est redécoupé.
  let seen = { id: id(), quoted: quoted() }
  watch(message, () => {
    const now = { id: id(), quoted: quoted() }
    const resplit = now.id === seen.id && now.quoted !== seen.quoted
    seen = now
    if (resplit || error.value || content.value?.incomplete) void load()
  })

  return { content, error, loading, retry: load }
}
