<script setup lang="ts">
/** Aide des raccourcis clavier, ouverte par « ? » ou depuis la palette. */
const open = defineModel<boolean>('open', { default: false })
</script>

<template>
  <UModal
    v-model:open="open"
    title="Raccourcis clavier"
    description="Ils marchent quand aucun champ de saisie n’a le focus."
    :ui="{ content: 'sm:max-w-md' }"
  >
    <template #body>
      <div class="flex flex-col gap-5">
        <section
          v-for="section in SHORTCUTS"
          :key="section.title"
          class="flex flex-col gap-1.5"
        >
          <h3 class="text-xs font-semibold tracking-wide text-muted uppercase">
            {{ section.title }}
          </h3>
          <div
            v-for="item in section.items"
            :key="item.label"
            class="flex items-center justify-between gap-3 text-sm"
          >
            <span>{{ item.label }}</span>
            <span class="flex items-center gap-1">
              <template
                v-for="key in item.keys"
                :key="key"
              >
                <span
                  v-if="key === '…'"
                  class="text-muted"
                >…</span>
                <UKbd
                  v-else
                  :value="key"
                />
              </template>
            </span>
          </div>
        </section>
      </div>
    </template>
  </UModal>
</template>
