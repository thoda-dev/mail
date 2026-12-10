import { computed, ref, watch } from 'vue'
import type { Ref } from 'vue'
import { commands } from '~/bindings'
import type { ImapAccountConfig_Deserialize, ServerConfig, Source } from '~/bindings'

/** Formulaire d'ajout de compte : recherche des réglages, puis connexion. Une réponse arrivée après une remise à zéro (adresse changée, fenêtre fermée ou rouverte) ne touche plus au formulaire. */
export function useAddAccount(open: Ref<boolean>, onAdded: (email: string) => void) {
  const email = ref('')
  const password = ref('')
  const displayName = ref('')
  const busy = ref<'searching' | 'connecting' | null>(null)
  const error = ref<string | null>(null)
  /** Fournisseur qui n'accepte que sa propre page de connexion (OAuth). */
  const oauthOnly = ref<string | null>(null)
  const config = ref<ImapAccountConfig_Deserialize | null>(null)
  const source = ref<Source | null>(null)
  /** Adresse pour laquelle `config` a été trouvée : changer d'adresse relance la recherche. */
  const configFor = ref('')
  const editServers = ref(false)

  const normalized = computed(() => email.value.trim().toLowerCase())
  const validEmail = computed(() => /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email.value.trim()))
  const canSubmit = computed(() => validEmail.value && password.value.length > 0 && !busy.value && !oauthOnly.value)

  /** Change à chaque remise à zéro : une opération lancée avant ne doit plus rien modifier. */
  let generation = 0

  function reset() {
    generation++
    busy.value = null
    error.value = null
    oauthOnly.value = null
    config.value = null
    source.value = null
    configFor.value = ''
    editServers.value = false
  }

  watch(open, (isOpen) => {
    if (!isOpen) return
    email.value = ''
    password.value = ''
    displayName.value = ''
    reset()
  })

  watch(normalized, (value) => {
    if (value !== configFor.value) reset()
  })

  async function submit() {
    if (!canSubmit.value) return
    error.value = null
    const started = generation
    const current = () => started === generation && open.value

    if (!config.value) {
      busy.value = 'searching'
      const address = email.value.trim()
      const searched = normalized.value
      const found = await commands.discoverAccount(address).finally(() => {
        if (current()) busy.value = null
      })
      // Adresse modifiée ou fenêtre fermée entre-temps : ces réglages ne la concernent plus, et le mot de passe ne doit pas leur être envoyé.
      if (!current() || normalized.value !== searched) return
      configFor.value = searched
      if (found.kind === 'oauthOnly') {
        oauthOnly.value = found.providerName
        return
      }
      if (found.kind === 'notFound') {
        config.value = guessed(address)
        editServers.value = true
        error.value = 'Réglages introuvables automatiquement. Vérifie-les ci-dessous, puis réessaie.'
        return
      }
      config.value = found.config
      source.value = found.source
    }

    busy.value = 'connecting'
    const address = email.value.trim()
    try {
      await commands.addImapAccount({
        email: address,
        password: password.value,
        displayName: displayName.value.trim() || null,
        config: config.value,
      })
      // Le compte est ajouté même si le formulaire a été rouvert : on le dit, sans fermer le nouveau.
      onAdded(address)
      if (current()) open.value = false
    }
    catch (e) {
      if (current()) error.value = String(e)
    }
    finally {
      if (current()) busy.value = null
    }
  }

  return { email, password, displayName, busy, error, oauthOnly, config, source, editServers, canSubmit, submit }
}

/** Réglages à compléter quand rien n'a été trouvé : les noms d'hôte les plus courants. */
function guessed(address: string): ImapAccountConfig_Deserialize {
  const domain = address.split('@')[1] ?? ''
  const server = (host: string, port: number): ServerConfig => ({ host, port, security: 'tls', username: address.trim() })
  return { imap: server(`imap.${domain}`, 993), smtp: server(`smtp.${domain}`, 465) }
}
