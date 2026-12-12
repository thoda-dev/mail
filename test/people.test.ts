import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { nextTick, ref } from 'vue'
import { senderOptions, senderValue, parseSenderValue } from '../app/utils/senders'
import { useContactsStore } from '../app/stores/contacts'
import { suggestionKey, useRecipientSuggestions } from '../app/composables/useRecipientSuggestions'
import { peopleToSave } from '../app/utils/people'

const backend = vi.hoisted(() => ({
  contacts: [] as { id: number, name: string, emails: string[] }[],
  queries: [] as string[],
  excluded: [] as string[][],
  pending: [] as { resolve: (list: unknown[]) => void }[],
}))

vi.mock('~/bindings', () => ({
  commands: {
    listContacts: async () => structuredClone(backend.contacts),
    saveContactAddress: async (name: string | null, email: string) => {
      backend.contacts.push({ id: backend.contacts.length + 1, name: name ?? email, emails: [email.toLowerCase()] })
      return backend.contacts.length
    },
    deleteContact: async (id: number) => {
      backend.contacts = backend.contacts.filter(c => c.id !== id)
      return null
    },
    suggestRecipients: (query: string, chosen: string[]) => {
      backend.queries.push(query)
      backend.excluded.push(chosen)
      return new Promise((resolve) => {
        backend.pending.push({ resolve })
      })
    },
  },
  events: {},
}))

const accounts = [
  { id: 1, label: 'Travail', email: 'alex@example.com' },
  { id: 2, label: 'Perso', email: 'alex@perso.example' },
]
const addresses = [{ id: 7, accountId: 1, email: 'hello@alex.example', displayName: 'Alex Studio' }]

describe('adresses d\'envoi', () => {
  it('chaque compte propose sa principale puis ses adresses d\'envoi', () => {
    expect(senderOptions(accounts as never, addresses as never).map(o => o.label)).toEqual([
      'Travail — alex@example.com',
      'Travail — hello@alex.example',
      'Perso — alex@perso.example',
    ])
  })

  it('la valeur du menu porte le compte et l\'adresse, la principale valant null', () => {
    expect(parseSenderValue(senderValue(1, null))).toEqual({ accountId: 1, from: null })
    expect(parseSenderValue(senderValue(1, 'hello@alex.example'))).toEqual({ accountId: 1, from: 'hello@alex.example' })
  })
})

describe('contacts', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    backend.contacts = [{ id: 1, name: 'Julien', emails: ['julien@exemple.fr'] }]
  })

  it('sait qui est enregistré, sans tenir compte de la casse, et se relit après un ajout ou une suppression', async () => {
    const contacts = useContactsStore()
    await contacts.load()
    expect(contacts.isSaved('Julien@Exemple.fr')).toBe(true)
    expect(contacts.isSaved('marie@exemple.fr')).toBe(false)
    await contacts.saveAddress('Marie', 'Marie@exemple.fr')
    expect(contacts.isSaved('marie@exemple.fr')).toBe(true)
    await contacts.remove(1)
    expect(contacts.list.map(c => c.name)).toEqual(['Marie'])
  })
})

describe('suggestions de destinataires', () => {
  beforeEach(() => {
    backend.queries = []
    backend.excluded = []
    backend.pending = []
    vi.useFakeTimers()
  })

  it('cherche quand la frappe s\'arrête, sans les adresses déjà choisies, et ignore une réponse périmée', async () => {
    const chosen = ['Julien <julien@exemple.fr>']
    const suggestions = useRecipientSuggestions(() => chosen)
    suggestions.search('ju')
    suggestions.search('jul')
    await vi.advanceTimersByTimeAsync(200)
    expect(backend.queries).toEqual(['jul'])
    expect(backend.excluded).toEqual([['julien@exemple.fr']])
    suggestions.search('juli')
    await vi.advanceTimersByTimeAsync(200)
    backend.pending[1]!.resolve([
      { name: 'Julien', email: 'julien@exemple.fr', saved: true },
      { name: 'Julie', email: 'julie@exemple.fr', saved: false },
    ])
    await vi.runAllTimersAsync()
    backend.pending[0]!.resolve([{ name: 'Périmé', email: 'old@exemple.fr', saved: false }])
    await vi.runAllTimersAsync()
    expect(suggestions.items.value.map(s => s.email)).toEqual(['julie@exemple.fr'])
    suggestions.search('')
    expect(suggestions.items.value).toEqual([])
  })
})

describe('suggestions périmées', () => {
  beforeEach(() => {
    backend.queries = []
    backend.excluded = []
    backend.pending = []
    vi.useFakeTimers()
  })

  it('une nouvelle saisie ne garde que les suggestions qui lui correspondent encore, sans attendre la réponse', async () => {
    const suggestions = useRecipientSuggestions(() => [])
    suggestions.search('ju')
    await vi.advanceTimersByTimeAsync(200)
    backend.pending[0]!.resolve([
      { name: 'Julien', email: 'julien@exemple.fr', saved: true },
      { name: 'Justine Hérault', email: 'jh@exemple.fr', saved: false },
    ])
    await vi.runAllTimersAsync()
    expect(suggestions.items.value).toHaveLength(2)
    suggestions.search('Justine He')
    expect(suggestions.items.value.map(s => s.email)).toEqual(['jh@exemple.fr'])
    suggestions.search('justine x')
    expect(suggestions.items.value).toEqual([])
  })
})

describe('validation et clavier', () => {
  beforeEach(() => {
    backend.queries = []
    backend.excluded = []
    backend.pending = []
    vi.useFakeTimers()
  })

  it('une adresse validée telle quelle annule la recherche en cours', async () => {
    const chosen = ref<string[]>([])
    const suggestions = useRecipientSuggestions(() => chosen.value)
    suggestions.search('alice@example.co')
    chosen.value = ['alice@example.co']
    await nextTick()
    await vi.advanceTimersByTimeAsync(200)
    expect(backend.queries).toEqual([])
    expect(suggestions.items.value).toEqual([])
  })

  it('une réponse déjà partie est ignorée une fois l\'adresse validée', async () => {
    const chosen = ref<string[]>([])
    const suggestions = useRecipientSuggestions(() => chosen.value)
    suggestions.search('alice@example.co')
    await vi.advanceTimersByTimeAsync(200)
    chosen.value = ['alice@example.co']
    await nextTick()
    backend.pending[0]!.resolve([{ name: null, email: 'alice@example.com', saved: false }])
    await vi.runAllTimersAsync()
    expect(suggestions.items.value).toEqual([])
  })

  it('les flèches, Entrée, Tab et Échap pilotent la liste, sauf pendant une composition', () => {
    const key = (k: string, extra: Partial<KeyboardEvent> = {}) => suggestionKey({ key: k, metaKey: false, ctrlKey: false, isComposing: false, keyCode: 0, ...extra })
    expect(key('ArrowDown')).toBe('next')
    expect(key('ArrowUp')).toBe('previous')
    expect(key('Enter')).toBe('choose')
    expect(key('Tab')).toBe('choose')
    expect(key('Escape')).toBe('close')
    expect(key('Enter', { metaKey: true })).toBeNull()
    expect(key('a')).toBeNull()
    expect(key('Enter', { isComposing: true })).toBeNull()
    expect(key('ArrowDown', { isComposing: true })).toBeNull()
    expect(key('Enter', { keyCode: 229 })).toBeNull()
  })
})

describe('enregistrer depuis un message', () => {
  it('propose l\'expéditeur puis les destinataires, sans moi, sans doublon ni contact déjà enregistré', () => {
    const message = {
      from: { name: 'Julien', email: 'julien@exemple.fr' },
      to: [{ name: 'Alex', email: 'HELLO@alex.example' }, { name: 'Marie', email: 'marie@exemple.fr' }],
      cc: [{ name: null, email: 'Julien@exemple.fr' }, { name: 'Paul', email: 'paul@exemple.fr' }],
    }
    const mine = new Set(['alex@example.com', 'hello@alex.example'])
    const saved = (email: string) => email === 'paul@exemple.fr'
    expect(peopleToSave(message as never, mine, saved).map(a => a.email)).toEqual(['julien@exemple.fr', 'marie@exemple.fr'])
  })
})
