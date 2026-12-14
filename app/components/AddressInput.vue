<script setup lang="ts">
import { useI18n } from 'vue-i18n'
import type { RecipientSuggestion_Serialize } from '~/bindings'

/** Destinataires, une étiquette par adresse, avec les contacts et les gens à qui j'ai écrit proposés pendant la frappe. Le découpage se fait ici : une virgule dans un nom entre guillemets ne coupe pas. */
const { t } = useI18n()
const model = defineModel<string[]>({ required: true })
defineProps<{ placeholder?: string, disabled?: boolean }>()

/** Jamais trouvé : UInputTags ne coupe rien lui-même. */
const NEVER = /(?!)/

const tags = computed({
  get: () => model.value,
  set: (list: string[]) => {
    const seen = new Set<string>()
    model.value = list.flatMap(splitAddresses).filter((a) => {
      const key = a.toLowerCase()
      if (seen.has(key)) return false
      seen.add(key)
      return true
    })
  },
})

const suggestions = useRecipientSuggestions(() => model.value)
const highlighted = ref(0)
/** Champ de saisie d'UInputTags, vu au premier événement : vidé quand une suggestion est choisie. */
let field: HTMLInputElement | null = null

watch(suggestions.items, () => {
  highlighted.value = 0
})

/** Une virgule ou un point-virgule tapé hors guillemets valide l'adresse ; sinon, la saisie cherche des suggestions. */
function onInput(event: Event) {
  const input = event.target
  if (!(input instanceof HTMLInputElement)) return
  field = input
  if (!endsWithSeparator(input.value)) {
    suggestions.search(input.value)
    return
  }
  const typed = input.value
  input.value = ''
  suggestions.clear()
  tags.value = [...model.value, typed]
}

function choose(suggestion: RecipientSuggestion_Serialize) {
  tags.value = [...model.value, formatAddress({ name: suggestion.name, email: suggestion.email })]
  if (field) field.value = ''
  suggestions.clear()
  field?.focus()
}

/** Flèches, Entrée et Tab choisissent dans la liste avant qu'UInputTags ne valide la saisie telle quelle ; Échap la ferme sans fermer la lecture. Une composition IME garde ses touches. */
function onKeydown(event: KeyboardEvent) {
  const items = suggestions.items.value
  const action = items.length ? suggestionKey(event) : null
  if (!action) return
  if (action === 'next' || action === 'previous') {
    highlighted.value = (highlighted.value + (action === 'next' ? 1 : items.length - 1)) % items.length
  }
  else if (action === 'choose') {
    const item = items[highlighted.value]
    if (item) choose(item)
  }
  else {
    suggestions.clear()
  }
  event.preventDefault()
  event.stopPropagation()
}
</script>

<template>
  <div
    class="relative min-w-0 flex-1"
    @input="onInput"
    @keydown.capture="onKeydown"
    @focusout="suggestions.clear()"
  >
    <UInputTags
      v-model="tags"
      :placeholder="placeholder"
      :disabled="disabled"
      :delimiter="NEVER"
      add-on-blur
      add-on-paste
      add-on-tab
      class="w-full"
    />
    <ul
      v-if="suggestions.items.value.length"
      role="listbox"
      :aria-label="t('composer.suggestions')"
      class="absolute inset-x-0 top-full z-20 mt-1 overflow-hidden rounded-md border border-default bg-default py-1 text-sm shadow-lg"
    >
      <li
        v-for="(item, index) in suggestions.items.value"
        :key="item.email"
        role="option"
        :aria-selected="index === highlighted"
        class="flex cursor-pointer items-center gap-2 px-3 py-1.5"
        :class="index === highlighted ? 'bg-elevated' : ''"
        @mousedown.prevent="choose(item)"
        @mouseenter="highlighted = index"
      >
        <UIcon
          :name="item.saved ? 'i-lucide-contact' : 'i-lucide-send'"
          class="size-3.5 shrink-0 text-muted"
        />
        <span
          v-if="item.name"
          class="truncate font-medium"
        >{{ item.name }}</span>
        <span class="truncate text-muted">{{ item.email }}</span>
      </li>
    </ul>
  </div>
</template>
