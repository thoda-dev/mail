<script setup lang="ts">
import { useI18n } from 'vue-i18n'

const { t } = useI18n()
type Preference = 'light' | 'system' | 'dark'

const colorMode = useColorMode()

const preference = computed<Preference>({
  get: () => (['light', 'dark'].includes(colorMode.preference) ? colorMode.preference as Preference : 'system'),
  set: (value) => { colorMode.preference = value },
})

const options = computed<{ value: Preference, icon: string, title: string }[]>(() => [
  { value: 'light', icon: 'i-lucide-sun', title: t('app.theme.light') },
  { value: 'system', icon: 'i-lucide-monitor', title: t('app.theme.system') },
  { value: 'dark', icon: 'i-lucide-moon', title: t('app.theme.dark') },
])
</script>

<template>
  <SegmentedControl
    v-model="preference"
    :options="options"
    :label="t('app.theme.label')"
  />
</template>
