<script setup lang="ts">
import { getVersion } from '@tauri-apps/api/app'
import { useI18n } from 'vue-i18n'

const { t } = useI18n()
const open = defineModel<boolean>('open', { default: false })
const version = ref('')
const repoUrl = 'https://github.com/thoda-dev/mail'

watch(open, async (isOpen) => {
  if (isOpen && inTauri && !version.value) version.value = await getVersion()
})
</script>

<template>
  <!-- Mentions légales (GPL-3.0, articles 5 d et 7 b) : les versions modifiées doivent les conserver, crédit compris (voir NOTICE). -->
  <UModal
    v-model:open="open"
    :title="t('app.about.title')"
    :ui="{ content: 'sm:max-w-md' }"
  >
    <template #body>
      <div class="selectable flex flex-col gap-3 text-sm">
        <p class="text-base font-semibold">
          Thoda Mail <span
            v-if="version"
            class="font-normal text-muted"
          >{{ version }}</span>
        </p>
        <p>{{ t('app.about.tagline') }}</p>
        <p>
          {{ t('app.about.basedOn') }}
          <a
            :href="repoUrl"
            class="text-primary hover:underline"
            @click.prevent="openExternal(repoUrl)"
          >github.com/thoda-dev/mail</a>
        </p>
        <p class="text-toned">
          {{ t('app.about.legal') }}
        </p>
      </div>
    </template>
  </UModal>
</template>
