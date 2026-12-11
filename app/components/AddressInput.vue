<script setup lang="ts">
/** Destinataires, une étiquette par adresse. Le découpage se fait ici : une virgule dans un nom entre guillemets ne coupe pas. */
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

/** Une virgule ou un point-virgule tapé hors guillemets valide l'adresse. */
function onInput(event: Event) {
  const input = event.target
  if (!(input instanceof HTMLInputElement) || !endsWithSeparator(input.value)) return
  const typed = input.value
  input.value = ''
  tags.value = [...model.value, typed]
}
</script>

<template>
  <div
    class="min-w-0 flex-1"
    @input="onInput"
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
  </div>
</template>
