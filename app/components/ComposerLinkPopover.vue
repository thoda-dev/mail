<script setup lang="ts">
import type { Editor } from '@tiptap/core'
import { useI18n } from 'vue-i18n'
import { linkTarget } from '~/utils/mailEditor'

/** Lien de l'éditeur visuel : sur la sélection, ou le lien sous le curseur à modifier. */
const props = defineProps<{ editor: Editor }>()

const { t } = useI18n()
const open = ref(false)
const url = ref('')

const active = computed(() => props.editor.isActive('link'))
const disabled = computed(() => !props.editor.isEditable || (props.editor.state.selection.empty && !active.value))

watch(open, (opened) => {
  if (opened) url.value = props.editor.getAttributes('link').href ?? ''
})

function apply() {
  const typed = url.value.trim()
  if (!typed) return
  // Un lien existant validé sans changement garde sa destination.
  const href = typed === props.editor.getAttributes('link').href ? typed : linkTarget(typed)
  const chain = props.editor.chain().focus().extendMarkRange('link').setLink({ href })
  if (props.editor.state.selection.empty && !active.value) chain.insertContent({ type: 'text', text: href })
  chain.run()
  open.value = false
}

function remove() {
  props.editor.chain().focus().extendMarkRange('link').unsetLink().run()
  open.value = false
}
</script>

<template>
  <UPopover
    v-model:open="open"
    :ui="{ content: 'p-0.5' }"
  >
    <UTooltip :text="t('composer.editor.link')">
      <UButton
        icon="i-lucide-link"
        color="neutral"
        active-color="primary"
        variant="ghost"
        active-variant="soft"
        size="sm"
        :aria-label="t('composer.editor.link')"
        :active="active"
        :disabled="disabled"
      />
    </UTooltip>
    <template #content>
      <UInput
        v-model="url"
        autofocus
        type="url"
        variant="none"
        :placeholder="t('composer.editor.linkPlaceholder')"
        @keydown.enter.prevent="apply"
      >
        <div class="mr-0.5 flex items-center">
          <UButton
            icon="i-lucide-corner-down-left"
            variant="ghost"
            size="sm"
            :aria-label="t('composer.editor.applyLink')"
            :disabled="!url.trim()"
            @click="apply"
          />
          <UButton
            v-if="active"
            icon="i-lucide-unlink"
            color="neutral"
            variant="ghost"
            size="sm"
            :aria-label="t('composer.editor.removeLink')"
            @click="remove"
          />
        </div>
      </UInput>
    </template>
  </UPopover>
</template>
