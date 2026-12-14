import { ref } from 'vue'
import { commands } from '~/bindings'
import { t } from '~/i18n'

/** Signature d'un compte en cours d'édition, enregistrée au fil de la saisie. Les écritures passent l'une après l'autre, chacune avec le compte et le texte de sa saisie : changer de compte ne peut ni perdre ni mal ranger une modification. */
export function useSignatureEditor(delay = 400) {
  const html = ref('')
  const preview = ref('')
  const error = ref<string | null>(null)
  /** Signature en cours de chargement : le champ n'est pas éditable, une saisie serait écrasée. */
  const loading = ref(false)
  /** Signature lue : seule une lecture réussie rend le champ éditable, une saisie remplacerait sinon une signature jamais vue. */
  const ready = ref(false)
  const loadError = ref<string | null>(null)
  /** Compte dont la signature est affichée : une saisie ne s'enregistre que pour lui. */
  let loadedFor: number | null = null
  let pending: { id: number, html: string } | null = null
  let timer: ReturnType<typeof setTimeout> | undefined
  let writes: Promise<unknown> = Promise.resolve()
  /** Un chargement ou un aperçu qui répond après un plus récent ne s'affiche pas. */
  let loads = 0
  let previews = 0
  let previewTimer: ReturnType<typeof setTimeout> | undefined

  /** Écrit la saisie en attente, après les écritures précédentes. */
  function commit(): Promise<unknown> {
    clearTimeout(timer)
    timer = undefined
    const write = pending
    pending = null
    if (write) {
      writes = writes
        .then(() => commands.setAccountSignature(write.id, write.html))
        .catch((e) => {
          error.value = t('composer.signature.notSaved', { error: String(e) })
        })
    }
    return writes
  }

  async function refreshPreview() {
    const current = ++previews
    const value = html.value
    const rendered = value.trim() ? await commands.signaturePreview(value) : ''
    if (current === previews) preview.value = rendered
  }

  function edit(value: string) {
    if (loadedFor === null) return
    html.value = value
    pending = { id: loadedFor, html: value }
    clearTimeout(timer)
    timer = setTimeout(() => void commit(), delay)
    clearTimeout(previewTimer)
    previewTimer = setTimeout(() => void refreshPreview(), 200)
  }

  /** Affiche la signature d'un compte, une fois la saisie en cours enregistrée. */
  async function load(id: number | undefined) {
    const current = ++loads
    loadedFor = null
    ready.value = false
    loading.value = true
    error.value = null
    loadError.value = null
    await commit()
    let signature = ''
    try {
      if (id !== undefined) signature = (await commands.accountSignature(id)) ?? ''
    }
    catch (e) {
      if (current !== loads) return
      html.value = ''
      preview.value = ''
      loading.value = false
      loadError.value = `Signature illisible (${e instanceof Error ? e.message : e}).`
      return
    }
    if (current !== loads) return
    html.value = signature
    loadedFor = id ?? null
    loading.value = false
    ready.value = id !== undefined
    await refreshPreview()
  }

  return { html, preview, error, loading, ready, loadError, edit, load, commit }
}
