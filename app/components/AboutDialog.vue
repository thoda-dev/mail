<script setup lang="ts">
import { getVersion } from '@tauri-apps/api/app'

const open = defineModel<boolean>('open', { default: false })
const version = ref('')
const repoUrl = 'https://github.com/thoda-dev/mail'

watch(open, async (isOpen) => {
  if (isOpen && inTauri && !version.value) version.value = await getVersion()
})
</script>

<template>
  <!--
    Mentions légales appropriées (GPL-3.0, articles 5 d et 7 b) :
    les versions modifiées doivent conserver ce contenu, crédit compris (voir NOTICE).
  -->
  <UModal
    v-model:open="open"
    title="À propos de Thoda Mail"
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
        <p>Client mail de bureau épuré, pensé pour le clavier.</p>
        <p>
          Basé sur Thoda Mail —
          <a
            :href="repoUrl"
            class="text-primary hover:underline"
            @click.prevent="openExternal(repoUrl)"
          >github.com/thoda-dev/mail</a>
        </p>
        <p class="text-toned">
          © 2026 Thomas — thoda.dev. Logiciel libre sous licence GNU GPL version 3 ou ultérieure,
          avec une condition d’attribution (fichier NOTICE). Fourni sans aucune garantie.
        </p>
      </div>
    </template>
  </UModal>
</template>
