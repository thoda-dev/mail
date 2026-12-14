<script setup lang="ts">
import { useI18n } from 'vue-i18n'

defineEmits<{ openPalette: [], compose: [] }>()

const { t } = useI18n()
const mail = useMailStore()

const { reserveTrafficLights } = useWindowChrome()
</script>

<template>
  <!-- Toute la barre sert à déplacer la fenêtre, sauf ses boutons et champs. -->
  <header
    data-tauri-drag-region="deep"
    class="flex flex-wrap items-center gap-4 border-b border-default bg-default py-3 pr-5"
    :class="reserveTrafficLights ? 'pl-[92px]' : 'pl-5'"
  >
    <div class="flex items-center gap-2.5">
      <div class="flex size-7 items-center justify-center rounded-lg bg-inverted text-inverted">
        <UIcon
          name="i-lucide-mail"
          class="size-4"
        />
      </div>
      <h1 class="text-base font-semibold">
        Thoda Mail
      </h1>
    </div>

    <button
      type="button"
      class="flex h-9 max-w-[520px] flex-[1_1_320px] items-center gap-2.5 rounded-lg border border-default bg-elevated px-3 text-left text-toned"
      @click="$emit('openPalette')"
    >
      <UIcon
        name="i-lucide-search"
        class="size-4"
      />
      <span class="flex-1">{{ t('app.header.searchPlaceholder') }}</span>
      <UKbd value="meta" />
      <UKbd value="K" />
    </button>

    <div class="ml-auto flex items-center gap-4">
      <ThemeSwitch />
      <UButton
        :label="t('app.header.new')"
        size="lg"
        :disabled="!mail.hasAccounts"
        class="font-semibold"
        @click="$emit('compose')"
      />
    </div>
  </header>
</template>
