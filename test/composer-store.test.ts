import { beforeEach, describe, expect, it, vi } from 'vitest'
import { nextTick } from 'vue'
import { createPinia, setActivePinia } from 'pinia'
import { useComposerStore } from '../app/stores/composer'
import { useMailStore } from '../app/stores/mail'
import { useReaderStore } from '../app/stores/reader'

const backend = vi.hoisted(() => ({
  sent: [] as unknown[],
  /** Retient l'envoi jusqu'à sa résolution. */
  gate: null as Promise<void> | null,
  failure: null as string | null,
  /** Avertissement renvoyé par un envoi réussi. */
  warning: null as string | null,
  replyDrafts: 0,
}))

vi.mock('~/bindings', () => ({
  commands: {
    replyDraft: async (message: number) => {
      backend.replyDrafts++
      await new Promise(resolve => setTimeout(resolve, 0))
      return {
        accountId: 2,
        from: 'hello@alex.example',
        to: [{ name: 'Julien', email: 'julien@exemple.fr' }],
        cc: [{ name: 'Martin, Marie', email: 'marie@exemple.fr' }],
        subject: `Re: message ${message}`,
      }
    },
    pickAttachments: async () => [{ path: '/Users/moi/devis.pdf', name: 'devis.pdf', size: 1200 }],
    sendMessage: async (draft: unknown) => {
      await backend.gate
      if (backend.failure) throw backend.failure
      backend.sent.push(draft)
      return backend.warning
    },
    openThread: async (id: number) => ({ id, accountId: 2, subject: 'Fil', messages: [{ id: 7, unread: false }] }),
    markThreadRead: async () => null,
  },
  events: {},
}))

const message = (id: number) => ({ id, messageId: `m${id}@exemple.fr` })
const thread = (accountId: number, ...ids: number[]) => ({ accountId, messages: ids.map(message) })

describe('useComposerStore', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    backend.sent = []
    backend.failure = null
    backend.warning = null
    backend.replyDrafts = 0
    backend.gate = null
    const mail = useMailStore()
    mail.accounts = [{ id: 1, kind: 'imap', email: 'moi@perso.fr', label: 'Perso' }, { id: 2, kind: 'imap', email: 'moi@travail.fr', label: 'Travail' }] as never
    mail.prefs.accounts = [2]
  })

  it('un nouveau message part du premier compte affiché, et son brouillon reste à la réouverture', () => {
    const composer = useComposerStore()
    composer.openNew()
    expect(composer.composingNew).toBe(true)
    expect(composer.fresh?.accountId).toBe(2)

    composer.fresh!.body = 'Bonjour'
    composer.closeNew()
    composer.openNew()
    expect(composer.fresh?.body).toBe('Bonjour')

    composer.discardNew()
    expect(composer.fresh).toBeNull()
    expect(composer.composingNew).toBe(false)
  })

  it('un brouillon dont le compte a disparu repart de zéro', () => {
    const composer = useComposerStore()
    composer.openNew()
    composer.fresh!.body = 'Bonjour'
    useMailStore().accounts = [{ id: 1, kind: 'imap', email: 'moi@perso.fr', label: 'Perso' }] as never
    useMailStore().prefs.accounts = null
    composer.openNew()
    expect(composer.fresh).toMatchObject({ accountId: 1, body: '' })
  })

  it('la réponse reçoit ses destinataires une fois, sans perdre ce qui est déjà écrit', async () => {
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 6, 7))!
    composer.replies[key]!.body = 'Oui'
    expect(composer.replies[key]!.ready).toBe(false)

    await composer.prepareReply(key, message(7))
    expect(composer.replies[key]).toMatchObject({
      accountId: 2,
      from: 'hello@alex.example',
      to: ['Julien <julien@exemple.fr>'],
      cc: ['"Martin, Marie" <marie@exemple.fr>'],
      subject: 'Re: message 7',
      replyTo: 7,
      replyToHeader: 'm7@exemple.fr',
      body: 'Oui',
      ready: true,
    })

    composer.replies[key]!.to = ['autre@exemple.fr']
    await composer.prepareReply(key, message(8))
    expect(composer.replies[key]!.to).toEqual(['autre@exemple.fr'])
    expect(backend.replyDrafts).toBe(1)
  })

  it('le message part de l\'adresse choisie : la principale par défaut', async () => {
    const composer = useComposerStore()
    composer.openNew()
    expect(composer.fresh!.from).toBeNull()
    Object.assign(composer.fresh!, { to: ['julien@exemple.fr'], body: 'Bonjour', from: 'hello@alex.example' })
    await composer.send(composer.fresh!)
    expect(backend.sent).toMatchObject([{ accountId: 2, from: 'hello@alex.example' }])
  })

  it('une adresse d\'envoi retirée du compte laisse ses brouillons repartir de la principale', async () => {
    const composer = useComposerStore()
    const mail = useMailStore()
    mail.addresses = [{ id: 7, accountId: 2, email: 'hello@alex.example', displayName: null }, { id: 8, accountId: 2, email: 'contact@alex.example', displayName: null }]
    const key = composer.reply(thread(2, 6, 7))!
    await composer.prepareReply(key, message(7))
    composer.openNew()
    composer.fresh!.from = 'contact@alex.example'
    mail.addresses = [{ id: 8, accountId: 2, email: 'contact@alex.example', displayName: null }]
    await nextTick()
    expect(composer.replies[key]!.from).toBeNull()
    expect(composer.fresh!.from).toBe('contact@alex.example')
  })

  it('une réponse envoyée laisse place à une nouvelle, vide', async () => {
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 6, 7))!
    await composer.prepareReply(key, message(7))
    composer.replies[key]!.body = 'Oui, **jeudi**.'
    await composer.send(composer.replies[key]!)
    expect(backend.sent).toEqual([{
      accountId: 2,
      from: 'hello@alex.example',
      to: ['Julien <julien@exemple.fr>'],
      cc: ['"Martin, Marie" <marie@exemple.fr>'],
      bcc: [],
      subject: 'Re: message 7',
      body: 'Oui, **jeudi**.',
      replyTo: 7,
      replyToHeader: 'm7@exemple.fr',
      attachments: [],
    }])
    expect(composer.replies[key]).toMatchObject({ body: '', ready: false })
    expect(composer.sending).toBe(false)
  })

  it('joint les fichiers choisis une fois chacun, et les envoie par leur chemin', async () => {
    const composer = useComposerStore()
    composer.openNew()
    await composer.attach(composer.fresh!)
    await composer.attach(composer.fresh!)
    expect(composer.fresh!.attachments.map(a => a.name)).toEqual(['devis.pdf'])
    Object.assign(composer.fresh!, { to: ['julien@exemple.fr'] })
    await composer.send(composer.fresh!)
    expect(backend.sent).toMatchObject([{ body: '', attachments: ['/Users/moi/devis.pdf'] }])
  })

  it('ce qui change pendant l’envoi n’est pas effacé avec le message parti', async () => {
    const composer = useComposerStore()
    composer.openNew()
    Object.assign(composer.fresh!, { to: ['julien@exemple.fr'], body: 'Bonjour' })
    let release!: () => void
    backend.gate = new Promise(resolve => (release = resolve))
    const sending = composer.send(composer.fresh!)
    composer.fresh!.body = 'Bonjour, et la suite'
    release()
    await sending
    expect(backend.sent).toMatchObject([{ body: 'Bonjour' }])
    expect(composer.fresh?.body).toBe('Bonjour, et la suite')
  })

  it('la réponse suivante se prépare d’elle-même, une seule fois à la fois', async () => {
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 6, 7))!
    await composer.prepareReply(key, message(7))
    composer.replies[key]!.body = 'Oui'
    await composer.send(composer.replies[key]!)
    expect(composer.replies[key]!.ready).toBe(false)

    await Promise.all([composer.prepareReply(key, message(7)), composer.prepareReply(key, message(7))])
    expect(composer.replies[key]!.ready).toBe(true)
    expect(backend.replyDrafts).toBe(2)
  })

  it('le retrait d’un compte emporte ses brouillons, même si son identifiant revient', async () => {
    const composer = useComposerStore()
    const mail = useMailStore()
    const work = composer.reply(thread(2, 6, 7))!
    await composer.prepareReply(work, message(7))
    composer.replies[work]!.body = 'Réponse du compte Travail'
    const perso = composer.reply(thread(1, 3))!
    composer.replies[perso]!.body = 'Réponse du compte Perso'
    composer.openNew()
    composer.fresh!.body = 'Nouveau depuis Travail'

    // Compte 2 retiré, puis un autre compte reçoit le même identifiant, et ses fils les mêmes messages.
    mail.accounts = [{ id: 1, kind: 'imap', email: 'moi@perso.fr', label: 'Perso' }, { id: 2, kind: 'imap', email: 'autre@exemple.fr', label: 'Autre' }] as never
    await nextTick()
    expect(composer.replies[work]).toBeUndefined()
    expect(composer.replies[composer.reply(thread(2, 6, 7))!]).toMatchObject({ body: '', ready: false })
    expect(composer.replies[perso]?.body).toBe('Réponse du compte Perso')
    expect(composer.fresh).toBeNull()
  })

  it('une préparation en cours pendant le retrait ne ressuscite pas le brouillon', async () => {
    const composer = useComposerStore()
    const mail = useMailStore()
    const key = composer.reply(thread(2, 6, 7))!
    const preparing = composer.prepareReply(key, message(7))
    mail.accounts = [{ id: 1, kind: 'imap', email: 'moi@perso.fr', label: 'Perso' }] as never
    await nextTick()
    await preparing
    expect(composer.replies[key]).toBeUndefined()
  })

  it('un fil qui reprend l’identifiant d’un autre ne retrouve pas sa réponse', async () => {
    const composer = useComposerStore()
    const key = composer.reply({ accountId: 2, messages: [message(6), message(7)] })!
    await composer.prepareReply(key, message(7))
    composer.replies[key]!.body = 'Pour Julien'

    // Même identifiants SQLite, autres messages.
    const reused = { accountId: 2, messages: [{ id: 6, messageId: 'autre-6@x' }, { id: 7, messageId: 'autre-7@x' }] }
    expect(composer.replies[composer.reply(reused)!]).toMatchObject({ body: '', ready: false, to: [] })
  })

  it('le message auquel on répond est revérifié par son Message-ID', async () => {
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 6, 7))!
    await composer.prepareReply(key, message(7))

    // Le message 7 a disparu du fil : la réponse se prépare de nouveau, l'identifiant 7 désignant peut-être un autre message.
    expect(composer.reply(thread(2, 6, 9))).toBe(key)
    expect(composer.replies[key]).toMatchObject({ ready: false, replyTo: null })

    // Il a changé d'identifiant SQLite : on le suit.
    await composer.prepareReply(key, message(9))
    expect(composer.reply({ accountId: 2, messages: [message(6), { id: 42, messageId: 'm9@exemple.fr' }] })).toBe(key)
    expect(composer.replies[key]!.replyTo).toBe(42)
  })

  it('une préparation dont le message a disparu entre-temps n’est pas appliquée', async () => {
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 6, 7))!
    const preparing = composer.prepareReply(key, message(7))
    // La synchro retire le message 7 pendant la préparation.
    composer.reply(thread(2, 6))
    await preparing
    expect(composer.replies[key]).toMatchObject({ ready: false, replyTo: null, to: [] })
  })

  it('une préparation dont le message a changé d’identifiant est refaite', async () => {
    const composer = useComposerStore()
    const key = composer.reply(thread(2, 6, 7))!
    const preparing = composer.prepareReply(key, message(7))
    // Même message, autre identifiant : l'ancien peut désigner un autre message.
    composer.reply({ accountId: 2, messages: [message(6), { id: 42, messageId: 'm7@exemple.fr' }] })
    await preparing
    expect(composer.replies[key]!.ready).toBe(false)

    await composer.prepareReply(key, { id: 42, messageId: 'm7@exemple.fr' })
    expect(composer.replies[key]).toMatchObject({ ready: true, replyTo: 42 })
  })

  it('la réponse suit son message dans le fil qui absorbe le sien, affiché ou non', () => {
    const composer = useComposerStore()
    composer.replies[composer.reply(thread(2, 3))!]!.body = 'Réponse au fil A'
    composer.replies[composer.reply(thread(2, 5))!]!.body = 'Réponse au fil B'

    // A et B réunis : les deux réponses n'en font plus qu'une, rien n'est perdu.
    const merged = composer.reply(thread(2, 3, 5, 8))!
    expect(composer.replies[merged]?.body).toBe('Réponse au fil A\n\nRéponse au fil B')
    expect(Object.keys(composer.replies)).toEqual([merged])
  })

  it('un nouveau message envoyé ferme la rédaction', async () => {
    const composer = useComposerStore()
    composer.openNew()
    Object.assign(composer.fresh!, { to: ['julien@exemple.fr'], subject: 'Salut', body: 'Bonjour' })
    await composer.send(composer.fresh!)
    expect(backend.sent).toHaveLength(1)
    expect(composer.fresh).toBeNull()
    expect(composer.composingNew).toBe(false)
  })

  it('un envoi réussi transmet ce qu’il faut quand même signaler', async () => {
    const composer = useComposerStore()
    composer.openNew()
    Object.assign(composer.fresh!, { to: ['julien@exemple.fr'], body: 'Bonjour' })
    backend.warning = 'Le message est parti, mais sa copie n’a pas pu être rangée dans Envoyés.'
    await expect(composer.send(composer.fresh!)).resolves.toBe(backend.warning)
    expect(composer.fresh).toBeNull()
  })

  it('un envoi refusé garde le brouillon', async () => {
    const composer = useComposerStore()
    composer.openNew()
    Object.assign(composer.fresh!, { to: ['julien@exemple.fr'], body: 'Bonjour' })
    backend.failure = 'Envoi impossible : authentification refusée'
    await expect(composer.send(composer.fresh!)).rejects.toBe(backend.failure)
    expect(composer.fresh?.body).toBe('Bonjour')
    expect(composer.composingNew).toBe(true)
    expect(composer.sending).toBe(false)
  })

  it('ouvrir un fil referme le nouveau message, sans le perdre', async () => {
    const composer = useComposerStore()
    composer.openNew()
    composer.fresh!.body = 'Bonjour'
    await useReaderStore().open(3)
    expect(composer.composingNew).toBe(false)
    expect(composer.fresh?.body).toBe('Bonjour')
  })
})
