import { computed, ref, watch } from 'vue'
import type { Ref } from 'vue'
import { commands } from '~/bindings'
import { t } from '~/i18n'
import type { ImapAccountConfig_Deserialize, OauthProvider, ServerConfig, Source } from '~/bindings'

/** Formulaire d'ajout de compte : connexion dans le navigateur (Google, Microsoft), ou recherche des réglages puis connexion par mot de passe. Une réponse arrivée après une remise à zéro (adresse changée, fenêtre fermée ou rouverte) ne touche plus au formulaire. */
export function useAddAccount(open: Ref<boolean>, onAdded: (email: string) => void) {
  const email = ref('')
  const password = ref('')
  const displayName = ref('')
  const busy = ref<'searching' | 'connecting' | 'browser' | null>(null)
  const error = ref<string | null>(null)
  /** Fournisseur qui n'accepte que sa propre page de connexion (OAuth) ; `provider` manque si l'appli ne sait pas l'ouvrir. */
  const oauthOnly = ref<{ name: string, provider: OauthProvider | null } | null>(null)
  /** Fournisseur dont la page est ouverte dans le navigateur. */
  const signingIn = ref<OauthProvider | null>(null)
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
    signingIn.value = null
    config.value = null
    source.value = null
    configFor.value = ''
    editServers.value = false
  }

  watch(open, (isOpen) => {
    if (!isOpen) {
      cancelSignIn()
      return
    }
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
        oauthOnly.value = { name: found.providerName, provider: found.provider }
        return
      }
      if (found.kind === 'notFound') {
        config.value = guessed(address)
        editServers.value = true
        error.value = t('accounts.add.notFound')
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

  /** Le compte est choisi sur la page du fournisseur : l'adresse saisie ici ne sert pas. */
  async function signIn(provider: OauthProvider) {
    if (busy.value) return
    reset()
    const started = generation
    const current = () => started === generation && open.value
    busy.value = 'browser'
    signingIn.value = provider
    try {
      const address = await commands.addOauthAccount(provider, displayName.value.trim() || null)
      onAdded(address)
      if (current()) {
        // Avant de fermer : il n'y a plus rien à abandonner.
        reset()
        open.value = false
      }
    }
    catch (e) {
      if (current()) error.value = String(e)
    }
    finally {
      if (current()) {
        busy.value = null
        signingIn.value = null
      }
    }
  }

  function cancelSignIn() {
    if (busy.value !== 'browser') return
    void commands.cancelOauthSignIn()
    reset()
  }

  return { email, password, displayName, busy, error, oauthOnly, signingIn, config, source, editServers, canSubmit, submit, signIn, cancelSignIn }
}

/** Réglages à compléter quand rien n'a été trouvé : les noms d'hôte les plus courants. */
function guessed(address: string): ImapAccountConfig_Deserialize {
  const domain = address.split('@')[1] ?? ''
  const server = (host: string, port: number): ServerConfig => ({ host, port, security: 'tls', username: address.trim() })
  return { imap: server(`imap.${domain}`, 993), smtp: server(`smtp.${domain}`, 465) }
}
