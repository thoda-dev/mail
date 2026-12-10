<script setup lang="ts" generic="T extends string | boolean">
/** Contrôle segmenté de la maquette (Tous / Non lus, Fils / Lignes, thème). */
defineProps<{
  options: { value: T, label?: string, icon?: string, title?: string }[]
  label: string
}>()

const model = defineModel<T>({ required: true })
</script>

<template>
  <div
    role="group"
    :aria-label="label"
    class="flex items-center gap-0.5 rounded-lg bg-elevated p-0.5"
  >
    <button
      v-for="option in options"
      :key="String(option.value)"
      type="button"
      :aria-pressed="model === option.value"
      :aria-label="option.title"
      :title="option.title"
      class="flex h-7 items-center rounded-md text-xs font-medium transition-colors"
      :class="[
        option.icon ? 'px-2' : 'px-3',
        model === option.value
          ? 'bg-default text-highlighted shadow-xs'
          : 'text-toned hover:text-highlighted',
      ]"
      @click="model = option.value"
    >
      <UIcon
        v-if="option.icon"
        :name="option.icon"
        class="size-[15px]"
      />
      <span v-if="option.label">{{ option.label }}</span>
    </button>
  </div>
</template>
