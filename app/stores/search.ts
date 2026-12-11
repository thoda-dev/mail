import { ref } from 'vue'
import { defineStore } from 'pinia'
import { commands } from '~/bindings'
import type { SearchHit } from '~/bindings'

/** Saisie plus courte : trop de résultats pour être utiles. */
const MIN_LENGTH = 2
const DELAY = 150

/** Recherche de mails de la palette : lancée quand la frappe s'arrête ; seule la réponse à la dernière saisie compte. */
export const useSearchStore = defineStore('search', () => {
  const hits = ref<SearchHit[]>([])
  const loading = ref(false)
  const error = ref<string | null>(null)

  let generation = 0
  let timer: ReturnType<typeof setTimeout> | undefined

  function setTerm(term: string) {
    const query = term.trim()
    const current = ++generation
    clearTimeout(timer)
    if (query.length < MIN_LENGTH) {
      hits.value = []
      loading.value = false
      error.value = null
      return
    }
    loading.value = true
    timer = setTimeout(async () => {
      try {
        const found = await commands.searchMessages(query)
        if (current !== generation) return
        hits.value = found
        error.value = null
      }
      catch (e) {
        if (current !== generation) return
        hits.value = []
        error.value = String(e)
      }
      loading.value = false
    }, DELAY)
  }

  return { hits, loading, error, setTerm }
})
