import { beforeEach, describe, expect, it, vi } from 'vitest'
import { ref } from 'vue'
import { useAddAccount } from '../app/composables/useAddAccount'

const backend = vi.hoisted(() => ({
  /** Ajouts en cours : chacun attend qu'on le termine. */
  adds: [] as { email: string, settle: (error?: string) => void }[],
  /** Connexions ouvertes dans le navigateur. */
  signIns: [] as { provider: string, settle: (error?: string) => void }[],
  cancelled: 0,
  discovery: null as unknown,
}))

vi.mock('~/bindings', () => ({
  commands: {
    discoverAccount: async () => backend.discovery ?? ({
      kind: 'found',
      source: 'autoconfig',
      config: { imap: { host: 'imap.exemple.fr', port: 993, security: 'tls', username: 'a@exemple.fr' }, smtp: null },
    }),
    addImapAccount: (input: { email: string }) =>
      new Promise((resolve, reject) => {
        backend.adds.push({ email: input.email, settle: error => (error ? reject(error) : resolve(null)) })
      }),
    addOauthAccount: (provider: string) =>
      new Promise((resolve, reject) => {
        backend.signIns.push({ provider, settle: error => (error ? reject(error) : resolve('moi@gmail.com')) })
      }),
    cancelOauthSignIn: async () => { backend.cancelled++ },
  },
}))

async function flush() {
  await new Promise(resolve => setTimeout(resolve, 0))
}

/** Ouvre le dialogue et lance l'ajout d'un compte, qui reste en attente du serveur. */
async function startAdding(form: ReturnType<typeof useAddAccount>, open: { value: boolean }, address: string) {
  open.value = true
  await flush()
  form.email.value = address
  form.password.value = 'secret'
  await flush()
  void form.submit()
  await flush()
}

describe('useAddAccount', () => {
  beforeEach(() => {
    backend.adds = []
    backend.signIns = []
    backend.cancelled = 0
    backend.discovery = null
  })

  it('n’applique pas l’échec d’un ajout au formulaire rouvert entre-temps', async () => {
    const open = ref(false)
    const form = useAddAccount(open, () => {})
    await startAdding(form, open, 'ancien@exemple.fr')

    open.value = false
    await flush()
    open.value = true
    await flush()
    form.email.value = 'nouveau@exemple.fr'
    await flush()

    backend.adds[0]!.settle('mot de passe refusé')
    await flush()
    expect(form.error.value).toBeNull()
    expect(form.busy.value).toBeNull()
  })

  it('ne ferme pas le formulaire rouvert quand l’ancien ajout réussit', async () => {
    const open = ref(false)
    const added: string[] = []
    const form = useAddAccount(open, email => added.push(email))
    await startAdding(form, open, 'ancien@exemple.fr')

    open.value = false
    await flush()
    open.value = true
    await flush()

    backend.adds[0]!.settle()
    await flush()
    expect(open.value).toBe(true)
    expect(added).toEqual(['ancien@exemple.fr'])
  })

  it('ferme le formulaire quand l’ajout réussit', async () => {
    const open = ref(false)
    const form = useAddAccount(open, () => {})
    await startAdding(form, open, 'a@exemple.fr')
    backend.adds[0]!.settle()
    await flush()
    expect(open.value).toBe(false)
  })

  it('ajoute le compte choisi dans le navigateur, sans adresse ni mot de passe', async () => {
    const open = ref(true)
    const added: string[] = []
    const form = useAddAccount(open, email => added.push(email))
    void form.signIn('google')
    await flush()
    expect(form.signingIn.value).toBe('google')
    void form.signIn('microsoft')
    expect(backend.signIns).toHaveLength(1)

    backend.signIns[0]!.settle()
    await flush()
    expect(added).toEqual(['moi@gmail.com'])
    expect(open.value).toBe(false)
    expect(backend.cancelled).toBe(0)
  })

  it('abandonne la connexion du navigateur quand la fenêtre se ferme', async () => {
    const open = ref(true)
    const form = useAddAccount(open, () => {})
    void form.signIn('google')
    await flush()
    open.value = false
    await flush()
    expect(backend.cancelled).toBe(1)

    open.value = true
    await flush()
    void form.signIn('microsoft')
    backend.signIns[0]!.settle('Connexion abandonnée.')
    await flush()
    expect(form.error.value).toBeNull()
    expect(form.signingIn.value).toBe('microsoft')
  })

  it('retient le fournisseur qui refuse les mots de passe', async () => {
    backend.discovery = { kind: 'oauthOnly', providerName: 'Outlook.com', provider: 'microsoft' }
    const open = ref(false)
    const form = useAddAccount(open, () => {})
    await startAdding(form, open, 'moi@outlook.fr')
    expect(form.oauthOnly.value).toEqual({ name: 'Outlook.com', provider: 'microsoft' })
    expect(form.canSubmit.value).toBe(false)
    expect(backend.adds).toHaveLength(0)
  })
})
