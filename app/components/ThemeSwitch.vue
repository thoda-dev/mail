<script setup lang="ts">
type Preference = 'light' | 'system' | 'dark'

const colorMode = useColorMode()

const preference = computed<Preference>({
  get: () => (['light', 'dark'].includes(colorMode.preference) ? colorMode.preference as Preference : 'system'),
  set: (value) => { colorMode.preference = value },
})

const options: { value: Preference, icon: string, title: string }[] = [
  { value: 'light', icon: 'i-lucide-sun', title: 'Thème clair' },
  { value: 'system', icon: 'i-lucide-monitor', title: 'Thème du système' },
  { value: 'dark', icon: 'i-lucide-moon', title: 'Thème sombre' },
]
</script>

<template>
  <SegmentedControl
    v-model="preference"
    :options="options"
    label="Thème"
  />
</template>
