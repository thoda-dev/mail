import { ref, watch } from 'vue'
import { commands } from '~/bindings'
import type { RecipientSuggestion_Serialize } from '~/bindings'
import { emailOf } from '~/utils/address'

const DELAY = 120

/** Minuscules sans accents, comme le tri côté Rust. */
function fold(text: string): string {
  return text.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase()
}

/** Destinataires proposés pendant la saisie, sans ceux déjà choisis (`chosen`, tels que saisis). Seule la réponse à la dernière saisie compte. */
export function useRecipientSuggestions(chosen: () => string[]) {
  const items = ref<RecipientSuggestion_Serialize[]>([])
  let generation = 0
  let timer: ReturnType<typeof setTimeout> | undefined

  function search(query: string) {
    const current = ++generation
    clearTimeout(timer)
    const typed = query.trim()
    if (!typed) {
      items.value = []
      return
    }
    // Entrée ou Tab ne doivent pas choisir une suggestion qui ne correspond plus à la saisie, le temps que la réponse arrive.
    const folded = fold(typed)
    items.value = items.value.filter(s => fold(s.email).includes(folded) || (s.name !== null && fold(s.name).includes(folded)))
    timer = setTimeout(async () => {
      // Écartés côté Rust avant sa limite, et revérifiés ici si la liste a changé entre-temps.
      const found = await commands.suggestRecipients(typed, chosen().map(emailOf)).catch(() => [])
      if (current !== generation) return
      const taken = new Set(chosen().map(emailOf))
      items.value = found.filter(s => !taken.has(s.email.toLowerCase()))
    }, DELAY)
  }

  function clear() {
    generation++
    clearTimeout(timer)
    items.value = []
  }

  // Une adresse validée telle quelle (Entrée, virgule, collage) vide le champ sans événement `input` : la recherche de cette saisie n'a plus lieu d'être.
  watch(chosen, clear)

  return { items, search, clear }
}

export type SuggestionKey = 'next' | 'previous' | 'choose' | 'close'

/** Action d'une touche sur la liste proposée. Rien pendant une composition IME (Safari la signale par le code 229) : Entrée et les flèches y servent à la saisie. */
export function suggestionKey(event: Pick<KeyboardEvent, 'key' | 'metaKey' | 'ctrlKey' | 'isComposing' | 'keyCode'>): SuggestionKey | null {
  if (event.isComposing || event.keyCode === 229) return null
  switch (event.key) {
    case 'ArrowDown': return 'next'
    case 'ArrowUp': return 'previous'
    case 'Enter':
    case 'Tab': return event.metaKey || event.ctrlKey ? null : 'choose'
    case 'Escape': return 'close'
    default: return null
  }
}
